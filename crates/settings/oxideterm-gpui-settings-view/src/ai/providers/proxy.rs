use super::*;

pub(crate) const PROXY_MODES: [(Mode, &str); 5] = [
    (
        Mode::Application,
        "settings_view.help.update_proxy_mode_application",
    ),
    (Mode::Direct, "settings_view.help.update_proxy_mode_direct"),
    (Mode::System, "settings_view.help.update_proxy_mode_system"),
    (
        Mode::Shared,
        "settings_view.network.application_mode_shared",
    ),
    (Mode::Custom, "settings_view.help.update_proxy_mode_custom"),
];

impl AiProviderSettingsView {
    pub(super) fn proxy_height(&self, index: usize) -> f32 {
        let config = &self.proxies[index];
        let mut rows = 1;
        if !self.session_only && config.mode == Mode::Custom {
            rows +=
                5 + usize::from(config.protocol == Protocol::Socks5) + 2 * usize::from(config.auth);
        }
        rows as f32 * 52.0
    }

    fn change_proxy(
        &self,
        index: usize,
        change: impl FnOnce(&mut ProviderProxy) + 'static,
        cx: &mut App,
    ) {
        let Some(id) = self.provider(index).map(|p| p.id.clone()) else {
            return;
        };
        self.edit_settings(
            move |settings| {
                if let Some(provider) = settings.ai.providers.get_mut(index)
                    && oxideterm_ai::provider_id(provider).as_ref() == Some(&id)
                {
                    ProviderProxy::edit(provider, change);
                }
            },
            cx,
        );
    }

    pub(super) fn proxy_fields(
        &self,
        index: usize,
        provider: &AiProviderView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let config = &self.proxies[index];
        let label = if self.session_only {
            "settings_view.ai.proxy_desktop_only"
        } else {
            PROXY_MODES
                .iter()
                .find(|(m, _)| *m == config.mode)
                .map(|(_, key)| *key)
                .unwrap_or("settings_view.ai.proxy_invalid")
        };
        let Some(controls) = (self.bindings.controls)(cx) else {
            return div().into_any_element();
        };
        let selector = controls.settings_select_control(
            SettingsSelect::AiProviderProxy(index),
            self.i18n.t(label),
            self.session_only,
            Some(self.tokens.metrics.settings_select_wide_width),
            cx,
        );
        let mut rows = div()
            .w_full()
            .min_w_0()
            .px(px(16.))
            .pb(px(12.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(self.ai_provider_field("settings_view.ai.provider_proxy", selector));
        if self.session_only || config.mode != Mode::Custom {
            return rows.into_any_element();
        }
        let mut protocols = div().flex().flex_wrap().gap(px(4.));
        for (protocol, key) in [
            (
                Protocol::Http,
                "settings_view.help.update_proxy_protocol_http",
            ),
            (
                Protocol::Https,
                "settings_view.help.update_proxy_protocol_https",
            ),
            (
                Protocol::Socks5,
                "settings_view.help.update_proxy_protocol_socks5",
            ),
        ] {
            protocols = protocols.child(
                oxideterm_gpui_ui::segmented_control_item(
                    &self.tokens,
                    self.i18n.t(key),
                    config.protocol == protocol,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.change_proxy(index, move |p| p.protocol = protocol, cx);
                        cx.stop_propagation();
                    }),
                ),
            );
        }
        rows = rows.child(self.ai_provider_field(
            "settings_view.network.protocol",
            protocols.into_any_element(),
        ));
        for (input, key, value) in [
            (
                SettingsInput::AiProxyHost(index),
                "settings_view.help.update_proxy_host",
                &config.host,
            ),
            (
                SettingsInput::AiProxyPort(index),
                "settings_view.help.update_proxy_port",
                &config.port,
            ),
            (
                SettingsInput::AiProxyNoProxy(index),
                "settings_view.network.no_proxy",
                &config.no_proxy,
            ),
        ] {
            let hint = if input == SettingsInput::AiProxyNoProxy(index) {
                "settings_view.network.no_proxy_hint"
            } else {
                key
            };
            rows = rows.child(
                self.ai_provider_field(key, self.field(input, value, self.i18n.t(hint), false, cx)),
            );
        }
        if config.protocol == Protocol::Socks5 {
            rows = rows.child(
                self.ai_provider_field(
                    "settings_view.network.remote_dns",
                    checkbox(
                        &self.tokens,
                        format!("provider-dns-{index}"),
                        String::new(),
                        config.remote_dns,
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.change_proxy(index, |p| p.remote_dns = !p.remote_dns, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .into_any_element(),
                ),
            );
        }
        rows = rows.child(
            self.ai_provider_field(
                "settings_view.network.auth",
                checkbox(
                    &self.tokens,
                    format!("provider-auth-{index}"),
                    self.i18n.t("settings_view.network.auth_password"),
                    config.auth,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, _, cx| {
                        this.change_proxy(index, |p| p.auth = !p.auth, cx);
                        cx.stop_propagation();
                    }),
                )
                .into_any_element(),
            ),
        );
        if config.auth {
            rows = rows.child(self.ai_provider_field(
                "settings_view.network.username",
                self.field(
                    SettingsInput::AiProxyUsername(index),
                    &config.username,
                    self.i18n.t("settings_view.network.username"),
                    false,
                    cx,
                ),
            ));
            let input = SettingsInput::AiProxyPassword(index);
            let frame = controls.ime.frame(input, "", cx);
            let disabled = !config.valid_endpoint() || !frame.focused || frame.value.is_empty();
            let placeholder = if config.password_ref.is_some() {
                "settings_view.ai.proxy_replace_password"
            } else {
                "settings_view.network.password"
            };
            let provider_id = provider.id.clone();
            let password = div()
                .flex()
                .gap(px(8.))
                .child(div().flex_1().min_w_0().child(self.field(
                    input,
                    "",
                    self.i18n.t(placeholder),
                    true,
                    cx,
                )))
                .child(self.workspace_toolbar_action_button(
                    self.i18n.t("settings_view.network.save_password"),
                    None,
                    ToolbarButtonOptions {
                        button: ButtonOptions {
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            radius: ButtonRadius::Md,
                            disabled,
                        },
                        height: Some(32.),
                        font_size: Some(self.tokens.metrics.ui_text_xs),
                        ..ToolbarButtonOptions::default()
                    },
                    cx.listener(move |this, _, _, cx| {
                        (this.bindings.request)(
                            AiProviderRequest::SaveProxyPassword {
                                index,
                                provider_id: provider_id.clone(),
                            },
                            cx,
                        );
                        cx.stop_propagation();
                    }),
                ));
            rows = rows.child(self.ai_provider_field(
                "settings_view.network.password",
                password.into_any_element(),
            ));
        }
        if (!config.host.is_empty() && !config.port.is_empty() && !config.valid_endpoint())
            || (config.auth && config.password_ref.is_none())
        {
            let key = if config.valid_endpoint() {
                "settings_view.ai.proxy_save_required"
            } else {
                "settings_view.ai.proxy_invalid"
            };
            rows = rows.child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t(key)),
            );
        }
        rows.into_any_element()
    }
}
