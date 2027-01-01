use super::*;

impl AiProviderSettingsView {
    pub(super) fn ai_provider_settings_section(&self, cx: &mut Context<Self>) -> AnyElement {
        let expanded = self.expanded;
        let summary = self.i18n.t_count(
            "settings_view.ai.provider_settings_summary",
            self.providers.len() as u64,
        );
        // Render provider cards directly in the page's outer scroll flow so the
        // settings page keeps a single scrollbar with zero height-estimate clipping.
        let provider_list = expanded.then(|| {
            div()
                .w_full()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .children(self.provider_indices.iter().filter_map(|&provider_index| {
                    let provider = self.provider(provider_index)?;
                    Some(self.ai_provider_card(provider_index, provider, cx))
                }))
                .into_any_element()
        });

        section(
            &self.tokens,
            self.ai_collapsible_header(
                "settings_view.ai.provider_settings",
                summary,
                expanded,
                |this, _event, _window, cx| {
                    this.expanded = !this.expanded;
                    cx.emit(ProviderLayoutChanged);
                    cx.stop_propagation();
                    cx.notify();
                },
                cx,
            ),
            std::iter::once(self.ai_provider_add_controls(cx)).chain(provider_list),
        )
    }

    pub(super) fn ai_collapsible_header(
        &self,
        title_key: &str,
        summary: String,
        expanded: bool,
        on_click: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        settings_ai_collapsible_header(
            &self.tokens,
            self.i18n.t(title_key),
            summary,
            self.render_animated_chevron(
                (
                    gpui::SharedString::from(format!("ai-section-chevron-{title_key}")),
                    expanded as usize,
                ),
                expanded,
                16.0,
                rgb(self.tokens.ui.text_muted),
            ),
        )
        .on_mouse_down(MouseButton::Left, cx.listener(on_click))
        .into_any_element()
    }

    pub(super) fn add_ai_provider_from_selected_template(&mut self, cx: &mut Context<Self>) {
        let template = ai_provider_template_by_type(self.provider_type());
        let now_ms = current_time_millis();
        let id = generated_provider_id(template.provider_type, now_ms);
        let label = self.i18n.t(template.label_key);
        let id_for_edit = id.clone();
        self.edit_settings(
            move |settings| {
                ai_add_provider_from_template(
                    &mut settings.ai.providers,
                    &mut settings.ai.active_provider_id,
                    &mut settings.ai.active_model,
                    template,
                    id_for_edit,
                    label,
                    now_ms,
                );
            },
            cx,
        );
        self.expanded = true;
        self.expanded_providers.insert(id, true);
        cx.emit(ProviderLayoutChanged);
        cx.notify();
    }
}
