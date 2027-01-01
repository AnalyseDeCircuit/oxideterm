use super::*;

impl AiProviderSettingsView {
    pub(super) fn ai_provider_models(
        &self,
        index: usize,
        provider: &AiProviderView,
        visible_model_count: usize,
        hidden_count: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let provider_id = provider.id.clone();
        let models_expanded = self.settings_provider_models_expanded(&provider.id);
        let mut body = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .flex_wrap()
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
                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(self.tokens.ui.text))
                                    .child(self.i18n.t("settings_view.ai.available_models")),
                            )
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded_full()
                                    .bg(oxideterm_gpui_ui::control_soft_fill_color(&self.tokens))
                                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(self.tokens.ui.text_muted))
                                    .child(provider.models.len().to_string()),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(8.0))
                            .when(!self.session_only, |row| {
                                row.child(self.ai_provider_refresh_button(index, provider, cx))
                            })
                            .when(
                                provider.models.len() > AI_PROVIDER_VISIBLE_MODEL_LIMIT,
                                |row| {
                                    row.child(
                                        div()
                                            .text_size(px(self.tokens.metrics.ui_text_2xs))
                                            .text_color(rgb(self.tokens.ui.accent))
                                            .cursor_pointer()
                                            .child(if models_expanded {
                                                self.i18n.t("settings_view.ai.show_fewer_models")
                                            } else {
                                                self.i18n_count(
                                                    "settings_view.ai.show_all_models",
                                                    provider.models.len(),
                                                )
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _event, _window, cx| {
                                                    this.toggle_settings_provider_models(
                                                        &provider_id,
                                                        cx,
                                                    );
                                                    cx.stop_propagation();
                                                    cx.notify();
                                                }),
                                            ),
                                    )
                                },
                            ),
                    ),
            );

        if visible_model_count > 0 {
            let mut chips = div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .flex_wrap()
                .items_center()
                .gap(px(6.0));
            for model in provider.models.iter().take(visible_model_count) {
                chips = chips.child(self.ai_provider_model_chip(model.clone()));
            }
            if hidden_count > 0 {
                chips = chips.child(
                    div()
                        .px(px(6.0))
                        .py(px(2.0))
                        .text_size(px(self.tokens.metrics.ui_text_2xs))
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(format!("+{hidden_count}")),
                );
            }
            body = body.child(chips);
        }

        body = body.child(self.ai_provider_model_input(index, provider, cx));

        body.into_any_element()
    }

    fn ai_provider_model_input(
        &self,
        index: usize,
        provider: &AiProviderView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let input = SettingsInput::AiProviderNewModel(index);
        let can_add = (self.bindings.controls)(cx).is_some_and(|controls| {
            let frame = controls.ime.frame(input, "", cx);
            (self.session_only || frame.focused) && !frame.value.trim().is_empty()
        });
        let provider_id = provider.id.clone();
        let mut options = ToolbarButtonOptions::compact_text(
            ButtonVariant::Outline,
            ButtonRadius::Md,
            32.0,
            10.0,
            self.tokens.metrics.ui_text_xs,
        );
        options.button.disabled = !can_add;

        div()
            .w_full()
            .max_w(px(440.0))
            .min_w(px(0.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .min_w(px(0.0))
                    .flex_1()
                    .child(self.ai_provider_text_input_control(
                        input,
                        String::new(),
                        self.i18n.t("settings_view.ai.model_name_placeholder"),
                        cx,
                    )),
            )
            .child(self.workspace_toolbar_action_button(
                self.i18n.t("settings_view.ai.add_model"),
                None,
                options,
                cx.listener(move |this, _event, _window, cx| {
                    this.add_ai_provider_model(index, &provider_id, cx);
                    cx.stop_propagation();
                }),
            ))
            .into_any_element()
    }

    fn add_ai_provider_model(&mut self, index: usize, provider_id: &str, cx: &mut Context<Self>) {
        let input = SettingsInput::AiProviderNewModel(index);
        let Some(controls) = (self.bindings.controls)(cx) else {
            return;
        };
        let frame = controls.ime.frame(input, "", cx);
        let model = frame.value.trim().to_owned();
        if (!self.session_only && !frame.focused) || model.is_empty() {
            return;
        }
        let provider_id = provider_id.to_owned();
        let already_present = self
            .provider(index)
            .filter(|provider| provider.id == provider_id)
            .is_some_and(|provider| provider.models.contains(&model));
        if already_present {
            return;
        }
        self.edit_settings(
            move |settings| {
                ai_add_provider_model(&mut settings.ai.providers, index, &provider_id, &model);
            },
            cx,
        );
        (self.bindings.request)(AiProviderRequest::ClearModelDraft(input), cx);
        cx.notify();
    }

    pub(super) fn ai_provider_model_chip(&self, model: String) -> AnyElement {
        let modern = self.tokens.is_modern_shell();
        div()
            .rounded(px(if modern {
                self.tokens.radii.modern_capsule(24.0)
            } else {
                self.tokens.radii.sm
            }))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::control_border_color(&self.tokens)
            } else {
                rgba((self.tokens.ui.border << 8) | AI_PROVIDER_MODEL_BORDER_ALPHA)
            })
            .bg(if modern {
                oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
            } else {
                rgb(self.tokens.ui.bg)
            })
            .px(px(if modern { 10.0 } else { 6.0 }))
            .py(px(if modern { 3.0 } else { 2.0 }))
            .text_size(px(self.tokens.metrics.ui_text_2xs))
            .text_color(rgb(self.tokens.ui.text_secondary))
            .child(model)
            .into_any_element()
    }
}
