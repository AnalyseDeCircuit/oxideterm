// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    form_model::{
        ET_DEFAULT_PORT_TEXT, ET_DEFAULT_SERVER_EXECUTABLE, ET_DEFAULT_SSH_PORT_TEXT, EtIpFamily,
    },
    input::field_value,
};

impl ConnectionFormView {
    pub(in crate::views::form) fn render_et_plugin_status(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const PLUGIN_ID: &str = "com.oxideterm.terminal.et";
        let required = if self.environment.installed_plugins.contains(PLUGIN_ID) {
            self.plugin_requirement_message(PLUGIN_ID, &self.i18n.t("terminal.typeEt"), cx)
        } else {
            self.i18n.t("et_plugin.required")
        };
        div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.two))
            .child(self.render_terminal_plugin_status(
                self.environment.et_available,
                "et_plugin.ready",
                required,
                || FormAction::OpenEtPlugin,
                cx,
            ))
            .when(self.environment.et_available, |content| {
                content.child(self.render_connection_hint(self.i18n.t("et.form.capability_hint")))
            })
            .into_any_element()
    }

    pub(in crate::views::form) fn render_et_route(
        &self,
        layout: composer::StudioLayoutMetrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use NewConnectionField::*;
        let Some((enabled, auth, has_saved_password)) =
            self.connection_form_state(cx).form.as_ref().map(|form| {
                (
                    form.et_jumphost_enabled,
                    form.et_jumphost_auth_tab,
                    form.et_jumphost_saved_password_keychain_id.is_some(),
                )
            })
        else {
            return div().into_any_element();
        };
        let content = div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.metrics.modal_section_gap))
            .child(self.render_connection_hint(self.i18n.t("et.form.jump_route_hint")))
            .child(self.render_proxy_chain_section(false, cx))
            .child(self.form_hairline())
            .child(self.render_connection_switch_row(
                "et_jumphost_enabled",
                "et-jumphost-enabled",
                self.i18n.t("et.form.jumphost_enabled"),
                enabled,
                false,
                |form| {
                    form.et_jumphost_enabled = !form.et_jumphost_enabled;
                    if !form.et_jumphost_enabled {
                        form.et_jumphost_password.zeroize();
                        form.et_jumphost_key_passphrase.zeroize();
                    }
                },
                cx,
            ));
        if !enabled {
            return content.into_any_element();
        }
        let narrow = layout.narrow_content;
        content
            .child(self.et_field_pair(
                narrow,
                self.et_field(
                    "et.form.jumphost_host",
                    self.i18n.t("et.form.jumphost_host_placeholder"),
                    EtJumphostHost,
                    cx,
                ),
                self.et_field(
                    "et.form.jumphost_username",
                    String::new(),
                    EtJumphostUsername,
                    cx,
                ),
            ))
            .child(self.et_field_pair(
                narrow,
                self.et_field(
                    "et.form.jumphost_ssh_port",
                    ET_DEFAULT_SSH_PORT_TEXT.to_owned(),
                    EtJumphostSshPort,
                    cx,
                ),
                self.et_field(
                    "et.form.jumphost_et_port",
                    ET_DEFAULT_PORT_TEXT.to_owned(),
                    EtJumphostEtPort,
                    cx,
                ),
            ))
            .child(self.render_auth_selector(auth, AuthSelectorContext::EtJumphost, false, cx))
            .when(
                !self.mixed("et_jumphost_auth_tab", cx) && auth == SshAuthTab::Password,
                |content| {
                    content.child(self.render_connection_secret_field(
                        self.i18n.t("ssh.form.password"),
                        if has_saved_password {
                            self.i18n
                                .t("sessionManager.edit_properties.password_placeholder")
                        } else {
                            String::new()
                        },
                        EtJumphostPassword,
                        cx,
                    ))
                },
            )
            .when(
                !self.mixed("et_jumphost_auth_tab", cx)
                    && matches!(auth, SshAuthTab::SshKey | SshAuthTab::DefaultKey),
                |content| {
                    content
                        .when(auth == SshAuthTab::SshKey, |content| {
                            content.child(self.et_field(
                                "ssh.form.private_key",
                                "~/.ssh/id_ed25519".to_owned(),
                                EtJumphostKeyPath,
                                cx,
                            ))
                        })
                        .child(self.render_connection_secret_field(
                            self.i18n.t("ssh.form.passphrase"),
                            self.i18n.t("ssh.form.passphrase_placeholder"),
                            EtJumphostKeyPassphrase,
                            cx,
                        ))
                },
            )
            .child(self.et_field_pair(
                narrow,
                self.et_field(
                    "et.form.jumphost_server_executable",
                    ET_DEFAULT_SERVER_EXECUTABLE.to_owned(),
                    EtJumphostServerExecutable,
                    cx,
                ),
                self.et_field(
                    "et.form.jumphost_server_fifo",
                    self.i18n.t("et.form.server_fifo_placeholder"),
                    EtJumphostServerFifo,
                    cx,
                ),
            ))
            .into_any_element()
    }

    pub(in crate::views::form) fn render_et_options(
        &self,
        layout: composer::StudioLayoutMetrics,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use NewConnectionField::*;
        let Some((ip_family, legacy_ssh)) = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .map(|form| (form.et_ip_family, form.legacy_ssh_compatibility))
        else {
            return div().into_any_element();
        };
        let ip_options = [
            (EtIpFamily::Auto, "et.form.ip_auto"),
            (EtIpFamily::Ipv4, "et.form.ipv4"),
            (EtIpFamily::Ipv6, "et.form.ipv6"),
        ];
        let narrow = layout.narrow_content;
        div()
            .flex()
            .flex_col()
            .gap(px(self.tokens.metrics.modal_section_gap))
            .child(self.et_field_pair(
                narrow,
                self.et_field(
                    "et.form.et_port",
                    self.i18n.t("et.form.et_port_placeholder"),
                    EtPort,
                    cx,
                ),
                self.et_field(
                    "et.form.et_host",
                    self.i18n.t("et.form.et_host_placeholder"),
                    EtHostOverride,
                    cx,
                ),
            ))
            .child(self.et_field_pair(
                narrow,
                self.et_field(
                    "et.form.server_executable",
                    ET_DEFAULT_SERVER_EXECUTABLE.to_owned(),
                    EtServerExecutable,
                    cx,
                ),
                self.et_field(
                    "et.form.server_fifo",
                    self.i18n.t("et.form.server_fifo_placeholder"),
                    EtServerFifo,
                    cx,
                ),
            ))
            .child(form_field(
                &self.tokens,
                self.batch_segmented_label("et_ip_family", self.i18n.t("et.form.ip_family"), cx),
                self.render_sunken_segmented_track()
                    .children(ip_options.into_iter().map(|(value, key)| {
                        self.render_sunken_segmented_tab(
                            SharedString::from(key),
                            self.i18n.t(key),
                            !self.mixed("et_ip_family", cx) && ip_family == value,
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, _window, cx| {
                                this.update_connection_form_state(cx, |state| {
                                    if let Some(form) = state.form.as_mut() {
                                        form.assign("et_ip_family");
                                        form.et_ip_family = value;
                                    }
                                });
                                cx.notify();
                            }),
                        )
                    })),
            ))
            .child(self.et_field(
                "et.form.disconnect_timeout",
                self.i18n.t("et.form.disconnect_timeout_placeholder"),
                EtDisconnectTimeout,
                cx,
            ))
            .child(self.form_hairline())
            .child(self.et_field(
                "et.form.tunnels",
                self.i18n.t("et.form.tunnels_placeholder"),
                EtTunnels,
                cx,
            ))
            .child(self.et_field(
                "et.form.reverse_tunnels",
                self.i18n.t("et.form.reverse_tunnels_placeholder"),
                EtReverseTunnels,
                cx,
            ))
            .child(self.render_connection_hint(self.i18n.t("et.form.tunnels_hint")))
            .child(self.form_hairline())
            .child(
                self.et_field(
                    "ssh.form.default_project_directory",
                    self.i18n
                        .t("ssh.form.default_project_directory_placeholder"),
                    DefaultProjectDirectory,
                    cx,
                ),
            )
            .child(self.render_connection_pre_connect_command(cx))
            .child(self.et_field(
                "ssh.form.post_connect_command",
                self.i18n.t("ssh.form.post_connect_command_placeholder"),
                PostConnectCommand,
                cx,
            ))
            .child(self.form_hairline())
            .child(self.render_bootstrap_kerberos(cx))
            .child(self.et_field(
                "ssh.form.agent_endpoint",
                self.i18n.t("ssh.form.agent_endpoint_placeholder"),
                IdentityAgent,
                cx,
            ))
            .child(self.render_connection_switch_row_with_help(
                "legacy_ssh_compatibility",
                "et-legacy-ssh-help",
                "et-legacy-ssh-tooltip",
                "ssh.form.legacy_ssh_compatibility",
                "ssh.form.legacy_ssh_compatibility_hint",
                legacy_ssh,
                false,
                |form| form.legacy_ssh_compatibility = !form.legacy_ssh_compatibility,
                cx,
            ))
            .into_any_element()
    }

    fn et_field(
        &self,
        label_key: &'static str,
        placeholder: String,
        field: NewConnectionField,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let value = self
            .connection_form_state(cx)
            .form
            .as_ref()
            .and_then(|form| field_value(form, field))
            .unwrap_or_default()
            .to_owned();
        self.render_connection_field(
            self.i18n.t(label_key),
            &value,
            placeholder,
            field,
            false,
            cx,
        )
    }

    fn et_field_pair(&self, narrow: bool, left: AnyElement, right: AnyElement) -> Div {
        div()
            .w_full()
            .flex()
            .gap(px(self.tokens.spacing.three))
            .when(narrow, |row| row.flex_col())
            .child(div().flex_1().min_w_0().child(left))
            .child(div().flex_1().min_w_0().child(right))
    }
}
