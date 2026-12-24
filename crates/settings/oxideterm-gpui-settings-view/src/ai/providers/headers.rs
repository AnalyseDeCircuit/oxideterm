use super::*;
use oxideterm_ai::provider_headers::is_valid_provider_header;

const AI_PROVIDER_HEADER_ROW_HEIGHT: f32 = 38.0;

impl AiProviderSettingsView {
    pub(super) fn headers_editor_open(&self, provider: &AiProviderView) -> bool {
        self.expanded_headers.contains(&provider.id) || !provider.custom_header_names.is_empty()
    }

    pub(super) fn headers_height(&self, provider: &AiProviderView) -> f32 {
        if !self.headers_editor_open(provider) {
            return 44.0;
        }
        let saved_rows = provider.custom_header_names.len() as f32 * AI_PROVIDER_HEADER_ROW_HEIGHT;
        // Header label bar + saved rows + add-row inputs + security hint.
        44.0 + saved_rows + 42.0 + 28.0
    }

    pub(super) fn ai_provider_headers(
        &self,
        index: usize,
        provider: &AiProviderView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let provider_id = provider.id.clone();
        let editor_open = self.headers_editor_open(provider);
        let key_input = SettingsInput::AiProviderNewHeaderKey(index);
        let value_input = SettingsInput::AiProviderNewHeaderValue(index);

        let header_bar = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(self.tokens.ui.text_secondary))
                            .child(self.i18n.t("settings_view.mcp.extra_headers")),
                    )
                    .when(!provider.custom_header_names.is_empty(), |row| {
                        row.child(
                            div()
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded_full()
                                .bg(rgba((self.tokens.ui.accent << 8) | 0x1f))
                                .text_size(px(self.tokens.metrics.ui_text_2xs))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .text_color(rgb(self.tokens.ui.accent))
                                .child(provider.custom_header_names.len().to_string()),
                        )
                    }),
            )
            .when(!editor_open, |row| {
                let id = provider_id.clone();
                row.child(
                    self.workspace_toolbar_action_button(
                        self.i18n.t("settings_view.mcp.add_header"),
                        Some(Self::render_lucide_icon(
                            LucideIcon::Plus,
                            12.0,
                            rgb(self.tokens.ui.text_secondary),
                        )),
                        ToolbarButtonOptions {
                            button: ButtonOptions {
                                variant: ButtonVariant::Ghost,
                                size: ButtonSize::Sm,
                                radius: ButtonRadius::Md,
                                disabled: false,
                            },
                            height: Some(26.0),
                            font_size: Some(self.tokens.metrics.ui_text_xs),
                            icon_gap: Some(4.0),
                            ..ToolbarButtonOptions::default()
                        },
                        cx.listener(move |this, _event, _window, cx| {
                            this.expanded_headers.insert(id.clone());
                            cx.emit(ProviderLayoutChanged);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
                )
            });

        let mut container = div()
            .w_full()
            .min_w(px(0.0))
            .px(px(16.0))
            .pb(px(12.0))
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(header_bar);

        if !editor_open {
            return container.into_any_element();
        }

        for name in &provider.custom_header_names {
            let remove_name = name.clone();
            let remove_provider_id = provider_id.clone();
            container = container.child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .h(px(30.0))
                            .px(px(8.0))
                            .flex()
                            .items_center()
                            .rounded(px(self.tokens.radii.sm))
                            .border_1()
                            .border_color(rgba(
                                (self.tokens.ui.border << 8) | AI_PROVIDER_MODEL_BORDER_ALPHA,
                            ))
                            .bg(self.settings_panel_background(self.tokens.ui.bg_card, cx))
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text))
                            .overflow_hidden()
                            .child(name.clone()),
                    )
                    .child(
                        // Saved header values stay in the keystore and are never echoed back.
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .h(px(30.0))
                            .px(px(8.0))
                            .flex()
                            .items_center()
                            .rounded(px(self.tokens.radii.sm))
                            .border_1()
                            .border_color(rgba(
                                (self.tokens.ui.border << 8) | AI_PROVIDER_MODEL_BORDER_ALPHA,
                            ))
                            .bg(self.settings_panel_background(self.tokens.ui.bg_card, cx))
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .italic()
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child("••••••••"),
                    )
                    .child(
                        self.workspace_toolbar_action_button(
                            self.i18n.t("settings_view.ai.remove"),
                            None,
                            ToolbarButtonOptions {
                                button: ButtonOptions {
                                    variant: ButtonVariant::Ghost,
                                    size: ButtonSize::Sm,
                                    radius: ButtonRadius::Md,
                                    disabled: false,
                                },
                                height: Some(30.0),
                                font_size: Some(self.tokens.metrics.ui_text_xs),
                                text_color: Some(rgb(self.tokens.ui.error)),
                                hover_text_color: Some(rgb(self.tokens.ui.error)),
                                hover_background: Some(rgba((self.tokens.ui.error << 8) | 0x1a)),
                                ..ToolbarButtonOptions::default()
                            },
                            cx.listener(move |this, _event, _window, cx| {
                                (this.bindings.request)(
                                    AiProviderRequest::RemoveHeader {
                                        index,
                                        provider_id: remove_provider_id.clone(),
                                        name: remove_name.clone(),
                                    },
                                    cx,
                                );
                                cx.stop_propagation();
                            }),
                        )
                        .into_any_element(),
                    ),
            );
        }

        let can_add = (self.bindings.controls)(cx).is_some_and(|controls| {
            let name = controls.ime.frame(key_input, "", cx).value.trim();
            let value = controls.ime.frame(value_input, "", cx).value;
            is_valid_provider_header(name, value)
        });
        let save_provider_id = provider_id;
        container = container
            .child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(div().flex_1().min_w(px(0.0)).child(self.field(
                        key_input,
                        "",
                        "X-Custom-Header".to_owned(),
                        false,
                        cx,
                    )))
                    .child(div().flex_1().min_w(px(0.0)).child(self.field(
                        value_input,
                        "",
                        self.i18n.t("settings_view.mcp.header_value_placeholder"),
                        true,
                        cx,
                    )))
                    .child(
                        self.workspace_toolbar_action_button(
                            self.i18n.t("settings_view.ai.save"),
                            None,
                            ToolbarButtonOptions {
                                button: ButtonOptions {
                                    variant: ButtonVariant::Secondary,
                                    size: ButtonSize::Sm,
                                    radius: ButtonRadius::Md,
                                    disabled: !can_add,
                                },
                                height: Some(32.0),
                                font_size: Some(self.tokens.metrics.ui_text_xs),
                                ..ToolbarButtonOptions::default()
                            },
                            cx.listener(move |this, _event, _window, cx| {
                                (this.bindings.request)(
                                    AiProviderRequest::SaveHeader {
                                        index,
                                        provider_id: save_provider_id.clone(),
                                    },
                                    cx,
                                );
                                cx.stop_propagation();
                            }),
                        )
                        .into_any_element(),
                    ),
            )
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t("settings_view.ai.custom_headers_hint")),
            );

        container.into_any_element()
    }
}
