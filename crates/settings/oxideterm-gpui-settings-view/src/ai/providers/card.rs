use super::*;

impl AiProviderSettingsView {
    pub(super) fn ai_provider_card(
        &self,
        index: usize,
        provider: &AiProviderView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active_provider = self.active_provider_id.as_deref() == Some(provider.id.as_str());
        let expanded = self.settings_provider_expanded(&provider.id, active_provider);
        let models_expanded = self.settings_provider_models_expanded(&provider.id);
        let visible_model_count = if models_expanded {
            provider.models.len()
        } else {
            provider.models.len().min(AI_PROVIDER_VISIBLE_MODEL_LIMIT)
        };
        let hidden_count = provider.models.len().saturating_sub(visible_model_count);

        let modern = self.tokens.is_modern_shell();
        let divider = self.card_row_divider();
        let card_radius = if modern {
            self.tokens.radii.modern_scaled(10.0, 14.0)
        } else {
            self.tokens.radii.lg
        };
        let card_border = if active_provider {
            rgba((self.tokens.ui.accent << 8) | if modern { 0x66 } else { 0x99 })
        } else if modern {
            oxideterm_gpui_ui::control_border_color(&self.tokens)
        } else {
            rgba((self.tokens.ui.border << 8) | AI_PROVIDER_SECTION_BORDER_ALPHA)
        };
        let card_bg = if active_provider {
            rgba(
                (self.tokens.ui.accent << 8)
                    | if self.tokens.ui.is_light() {
                        0x0b
                    } else {
                        0x12
                    },
            )
        } else if modern {
            oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
        } else {
            rgba((self.tokens.ui.bg << 8) | 0xb3)
        };

        let mut card = div()
            .w_full()
            .min_w(px(0.0))
            .rounded(px(card_radius))
            .when(modern, |card| card.overflow_hidden().clip_rounded())
            .border_1()
            .border_color(card_border)
            .bg(card_bg)
            .flex()
            .flex_col()
            .child(self.ai_provider_card_header(provider, active_provider, expanded, cx));

        if expanded {
            let wrap_row = |content: AnyElement| {
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .border_t_1()
                    .border_color(divider)
                    .px(px(16.0))
                    .py(px(10.0))
                    .child(content)
            };

            let mut body = div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .child(wrap_row(
                    self.ai_provider_expanded_toolbar(index, provider, cx),
                ))
                .child(wrap_row(self.ai_provider_name_field(index, provider, cx)))
                .child(wrap_row(
                    self.ai_provider_base_url_field(index, provider, cx),
                ));

            if self
                .ai_provider_key_display_state(provider, cx)
                .shows_key_control()
            {
                body = body.child(wrap_row(self.ai_provider_key_input(index, provider, cx)));
            }
            if matches!(
                provider.provider_type.as_str(),
                "openai" | "openai_compatible" | "xai"
            ) {
                body = body.child(wrap_row(
                    self.ai_provider_protocol_field(index, provider, cx),
                ));
            }
            body = body
                .child(wrap_row(self.proxy_fields(index, provider, cx)))
                .child(wrap_row(self.ai_provider_headers(index, provider, cx)))
                .child(wrap_row(self.ai_provider_models(
                    index,
                    provider,
                    visible_model_count,
                    hidden_count,
                    cx,
                )));

            if provider.custom {
                body = body.child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .border_t_1()
                        .border_color(divider)
                        .px(px(16.0))
                        .py(px(10.0))
                        .flex()
                        .items_center()
                        .justify_end()
                        .child(self.ai_provider_remove_button(index, cx)),
                );
            }

            card = card.child(body);
        }

        card.into_any_element()
    }

    pub(super) fn ai_provider_card_header(
        &self,
        provider: &AiProviderView,
        active_provider: bool,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let provider_id = provider.id.clone();
        let provider_key_state = self.ai_provider_key_display_state(provider, cx);
        let provider_has_key = provider_key_state.has_usable_key();
        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .items_start()
            .justify_between()
            .gap(px(16.0))
            .p(px(16.0))
            .cursor_pointer()
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(self.tokens.ui.text))
                                    .child(provider.name.clone()),
                            )
                            .child(self.ai_provider_type_badge(provider.provider_type.clone()))
                            .when(self.is_web_provider(provider), |row| {
                                row.child(self.ai_provider_badge(
                                    self.i18n.t("settings_view.ai.provider_search_usage"),
                                    self.tokens.ui.text_muted,
                                    0x1a,
                                ))
                            })
                            .when(active_provider, |row| {
                                row.child(self.ai_provider_badge(
                                    self.i18n.t("settings_view.ai.active"),
                                    self.tokens.ui.accent,
                                    0x33,
                                ))
                            })
                            .child(self.ai_provider_badge(
                                if provider.enabled {
                                    self.i18n.t("settings_view.ai.provider_enabled")
                                } else {
                                    self.i18n.t("settings_view.ai.provider_disabled")
                                },
                                if provider.enabled {
                                    self.tokens.ui.success
                                } else {
                                    self.tokens.ui.text_muted
                                },
                                if provider.enabled { 0x1a } else { 0x33 },
                            )),
                    )
                    .child(
                        div()
                            .mt(px(0.0))
                            .flex()
                            .flex_wrap()
                            .gap_x(px(16.0))
                            .gap_y(px(4.0))
                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(self.i18n.t_count(
                                "settings_view.ai.provider_models_summary",
                                provider.models.len() as u64,
                            ))
                            .when(provider_key_state.shows_key_control(), |row| {
                                row.child(format!(
                                    "{}: {}",
                                    self.i18n.t("settings_view.ai.api_key"),
                                    if provider_has_key {
                                        self.i18n.t(if self.session_only {
                                            "settings_view.ai.browser_key_present"
                                        } else {
                                            "settings_view.ai.api_key_stored"
                                        })
                                    } else {
                                        self.i18n.t("settings_view.ai.api_key_missing")
                                    }
                                ))
                            }),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .when(!active_provider, |row| {
                        row.child(self.ai_provider_active_button(provider, active_provider, cx))
                    })
                    .child(self.render_animated_chevron(
                        (
                            gpui::SharedString::from(format!(
                                "ai-provider-chevron-{}",
                                provider.id
                            )),
                            expanded as usize,
                        ),
                        expanded,
                        16.0,
                        rgb(self.tokens.ui.text_muted),
                    )),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    let is_active_provider =
                        this.active_provider_id.as_deref() == Some(provider_id.as_str());
                    this.toggle_settings_provider_expanded(&provider_id, is_active_provider, cx);
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }
}
