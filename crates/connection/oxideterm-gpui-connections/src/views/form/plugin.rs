use super::*;
use oxideterm_gpui_ui::{
    button::button_with,
    scroll::{Scrollbar, ScrollbarAxis},
};

impl ConnectionFormView {
    pub(super) fn render_plugin_connection_modal(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let form = self.environment.plugin_form.as_ref()?;
        let theme = self.tokens.ui;
        let modal_max_height = f32::from(window.viewport_size().height)
            * self.tokens.metrics.modal_max_viewport_height_ratio;
        let shows_transport_selector = !form.editing;
        let (modal_width, studio_height) = composer::studio_modal_size(
            window,
            &self.tokens,
            shows_transport_selector,
            modal_max_height,
        );
        let studio_layout = composer::StudioLayoutMetrics::compute(
            modal_width,
            &self.tokens,
            shows_transport_selector,
        );
        let available = form.available;
        let can_connect = available && form.batch_count.is_none();
        let dirty = form.dirty;
        let counted = |key: &str, fallback: String| {
            form.batch_count
                .map(|count| self.i18n.t(key).replace("{{count}}", &count.to_string()))
                .unwrap_or(fallback)
        };
        let mut body = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .when_some((self.plugin_form_body)(cx), |column, content| {
                column.child(content)
            });
        if !available {
            body =
                body.child(self.render_prompt_feedback_box(
                    self.i18n.t("plugin.connections.unavailable"),
                    false,
                ));
        }
        if form.error {
            let mut message = self.i18n.t("plugin.connections.failed");
            if let Some(target) = &form.failed_target {
                message = format!("{target} · {message}");
            }
            body = body.child(self.render_prompt_feedback_box(message, false));
        }

        let scroll = self.selectable_text_scroll_handle("plugin-connection-form-scroll");
        let dialog = self
            .studio_dialog(modal_width, Some(studio_height), modal_max_height)
            .child(self.render_studio_top_chrome(
                counted("sessionManager.batch.edit_title", form.title.clone()),
                Some(form.subtitle.clone()),
                shows_transport_selector,
                false,
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .when(shows_transport_selector, |content| {
                        content.child(self.render_studio_protocol_sidebar(studio_layout, cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .relative()
                            .child(
                                div()
                                    .id("plugin-connection-form-scroll")
                                    .size_full()
                                    .px(px(studio_layout.content_padding_x))
                                    .py(px(16.0))
                                    .overflow_y_scroll()
                                    .track_scroll(&scroll)
                                    .child(body),
                            )
                            .child(Scrollbar::new(&scroll).axis(ScrollbarAxis::Vertical)),
                    ),
            )
            .child(
                modal_footer(&self.tokens)
                    .flex_none()
                    .h_auto()
                    .min_h(px(self.tokens.metrics.modal_footer_height))
                    .flex_wrap()
                    .when(!cfg!(target_os = "macos"), |footer| {
                        footer.bg(rgb(theme.bg_panel))
                    })
                    .px(px(studio_layout.content_padding_x))
                    .py(px(13.0))
                    .gap(px(8.0))
                    .child(
                        button_with(
                            &self.tokens,
                            self.i18n.t("plugin.connections.cancel"),
                            ButtonOptions::default(),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.request(FormAction::ClosePluginForm, Some(window), cx);
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .child(
                        button_with(
                            &self.tokens,
                            counted(
                                "sessionManager.batch.save",
                                self.i18n.t("plugin.connections.save"),
                            ),
                            ButtonOptions {
                                disabled: !dirty,
                                variant: if can_connect {
                                    ButtonVariant::Outline
                                } else {
                                    ButtonVariant::Default
                                },
                                ..Default::default()
                            },
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                if !dirty {
                                    return;
                                }
                                this.request(
                                    FormAction::SavePluginForm { connect: false },
                                    Some(window),
                                    cx,
                                );
                            }),
                        ),
                    )
                    .when(can_connect, |footer| {
                        footer.child(
                            button_with(
                                &self.tokens,
                                self.i18n.t("plugin.connections.save_connect"),
                                ButtonOptions {
                                    variant: ButtonVariant::Default,
                                    ..Default::default()
                                },
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.request(
                                        FormAction::SavePluginForm { connect: true },
                                        Some(window),
                                        cx,
                                    );
                                    cx.stop_propagation();
                                }),
                            ),
                        )
                    }),
            );
        Some(dialog)
    }
}
