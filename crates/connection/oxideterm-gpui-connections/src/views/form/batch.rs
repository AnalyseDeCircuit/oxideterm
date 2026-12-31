// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

impl NewConnectionField {
    pub(crate) fn batch_key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::LocalExecutable => "local_executable",
            Self::LocalArgs => "local_args",
            Self::LocalCwd => "local_cwd",
            Self::Host => "host",
            Self::Port => "port",
            Self::Username => "username",
            Self::RdpDomain => "rdp_domain",
            Self::VncRouteAddress => "remote_desktop_session_options.vnc.route_address",
            Self::VncRepeaterId => "remote_desktop_session_options.vnc.repeater_id",
            Self::RdpAlternateShell => "remote_desktop_session_options.rdp.alternate_shell",
            Self::RdpWorkDir => "remote_desktop_session_options.rdp.work_dir",
            Self::SpiceTlsPort => "spice_tls_port_text",
            Self::SpiceHostSubject => "remote_desktop_session_options.spice.host_subject",
            Self::SpiceTlsCiphers => "remote_desktop_session_options.spice.tls_ciphers",
            Self::SpiceProxy => "remote_desktop_session_options.spice.proxy",
            Self::Password => "password",
            Self::KeyPath => "key_path",
            Self::ManagedKeyId => "managed_key_id",
            Self::CertPath => "cert_path",
            Self::Passphrase => "passphrase",
            Self::GssapiServerIdentity => "gssapi_server_identity",
            Self::IdentityAgent => "identity_agent",
            Self::Group => "group",
            Self::Notes => "notes",
            Self::SshTerm => "terminal.term_type",
            Self::PostConnectCommand => "post_connect_command",
            Self::DefaultProjectDirectory => "default_project_directory",
            Self::PreConnectCommand => "pre_connect_command",
            Self::ProxyCommand => "proxy_command",
            Self::UpstreamProxyHost => "upstream_proxy_host",
            Self::UpstreamProxyPort => "upstream_proxy_port",
            Self::UpstreamProxyNoProxy => "upstream_proxy_no_proxy",
            Self::UpstreamProxyUsername => "upstream_proxy_username",
            Self::UpstreamProxyPassword => "upstream_proxy_password",
            Self::Color => "color",
            Self::IconBackgroundColor => "icon_background_color",
            Self::SerialPortPath => "serial_port_path",
            Self::SerialBaudRate => "serial_baud_rate",
            Self::SerialProfileName => "serial_profile_name",
            Self::ContainerShell => "container.shell",
            Self::ContainerCommand => "container.custom_command",
            Self::ContainerDebugImage => "container.debug_image",
            Self::ContainerUser => "container.exec_user",
            Self::ContainerWorkdir => "container.exec_workdir",
            Self::TelnetProfileName => "telnet_profile_name",
            Self::BleProfileName => "ble.profile_name",
            Self::BleMtu => "ble.mtu",
            Self::MoshServerExecutable => "mosh_server_executable",
            Self::MoshUdpHost => "mosh_udp_host",
            Self::MoshUdpPort => "mosh_udp_port",
            Self::MoshLocale => "mosh_locale",
            Self::EtPort => "et_port",
            Self::EtHostOverride => "et_host_override",
            Self::EtServerExecutable => "et_server_executable",
            Self::EtServerFifo => "et_server_fifo",
            Self::EtDisconnectTimeout => "et_disconnect_timeout_secs",
            Self::EtTunnels => "et_tunnels",
            Self::EtReverseTunnels => "et_reverse_tunnels",
            Self::EtJumphostHost => "et_jumphost_host",
            Self::EtJumphostSshPort => "et_jumphost_ssh_port",
            Self::EtJumphostEtPort => "et_jumphost_et_port",
            Self::EtJumphostUsername => "et_jumphost_username",
            Self::EtJumphostPassword => "et_jumphost_password",
            Self::EtJumphostKeyPath => "et_jumphost_key_path",
            Self::EtJumphostKeyPassphrase => "et_jumphost_key_passphrase",
            Self::EtJumphostServerExecutable => "et_jumphost_server_executable",
            Self::EtJumphostServerFifo => "et_jumphost_server_fifo",
            Self::InitialRemotePath => "sftp_initial_remote_path",
            Self::ConnectTimeoutSeconds => "connect_timeout_seconds_text",
            Self::KeepAliveIntervalSeconds => "keep_alive_interval_seconds_text",
            Self::KeepAliveCountMax => "keep_alive_count_max_text",
            Self::StandaloneSftpSecondaryHost => "standalone_sftp_secondary.host",
            Self::StandaloneSftpSecondaryPort => "standalone_sftp_secondary.port",
            Self::StandaloneSftpSecondaryUsername => "standalone_sftp_secondary.username",
            Self::StandaloneSftpSecondaryPassword => "standalone_sftp_secondary.password",
            Self::StandaloneSftpSecondaryKeyPath => "standalone_sftp_secondary.key_path",
            Self::StandaloneSftpSecondaryManagedKeyId => "standalone_sftp_secondary.managed_key_id",
            Self::StandaloneSftpSecondaryCertPath => "standalone_sftp_secondary.cert_path",
            Self::StandaloneSftpSecondaryPassphrase => "standalone_sftp_secondary.passphrase",
            Self::StandaloneSftpSecondaryGssapiServerIdentity => {
                "standalone_sftp_secondary.gssapi_server_identity"
            }
            Self::StandaloneSftpSecondaryIdentityAgent => {
                "standalone_sftp_secondary.identity_agent"
            }
            Self::StandaloneSftpSecondaryInitialRemotePath => {
                "standalone_sftp_secondary.initial_remote_path"
            }
            Self::StandaloneSftpSecondaryConnectTimeoutSeconds => {
                "standalone_sftp_secondary.connect_timeout_seconds_text"
            }
            Self::StandaloneSftpSecondaryProxyCommand => "standalone_sftp_secondary.proxy_command",
            Self::StandaloneSftpSecondaryUpstreamProxyHost => {
                "standalone_sftp_secondary.upstream_proxy_host"
            }
            Self::StandaloneSftpSecondaryUpstreamProxyPort => {
                "standalone_sftp_secondary.upstream_proxy_port"
            }
            Self::StandaloneSftpSecondaryUpstreamProxyNoProxy => {
                "standalone_sftp_secondary.upstream_proxy_no_proxy"
            }
            Self::StandaloneSftpSecondaryUpstreamProxyUsername => {
                "standalone_sftp_secondary.upstream_proxy_username"
            }
            Self::StandaloneSftpSecondaryUpstreamProxyPassword => {
                "standalone_sftp_secondary.upstream_proxy_password"
            }
            _ => "",
        }
    }
}

impl NewConnectionSelect {
    pub(crate) fn batch_key(self) -> &'static str {
        match self {
            Self::LoginCredential => "shared_credential_id",
            Self::SecondaryLoginCredential => "standalone_sftp_secondary.shared_credential_id",
            Self::Totp => "totp_credential_id",
            Self::KeyAuthSource => "auth_tab",
            Self::ManagedKey => "managed_key_id",
            Self::RemoteDesktopSshGateway => "remote_desktop_ssh_gateway_connection_id",
            Self::LocalShell => "local_shell_id",
            Self::SerialPort => "serial_port_path",
            Self::SshTerm => "terminal.term_type",
            Self::SftpOnConnect => "sftp_on_connect_policy",
            Self::X11ForwardingMode => "x11_forwarding.mode",
            Self::X11UntrustedTimeout => "x11_forwarding.untrusted_timeout_seconds",
            Self::Group => "group",
            Self::StandaloneSftpSecondaryKeyAuthSource => "standalone_sftp_secondary.auth_tab",
            Self::StandaloneSftpSecondaryManagedKey => "standalone_sftp_secondary.managed_key_id",
            Self::UpstreamProxyPolicy => "upstream_proxy_policy",
            Self::UpstreamProxyProtocol => "upstream_proxy_protocol",
            Self::UpstreamProxyAuth => "upstream_proxy_auth",
            Self::StandaloneSftpSecondaryUpstreamProxyPolicy => {
                "standalone_sftp_secondary.upstream_proxy_policy"
            }
            Self::StandaloneSftpSecondaryUpstreamProxyProtocol => {
                "standalone_sftp_secondary.upstream_proxy_protocol"
            }
            Self::StandaloneSftpSecondaryUpstreamProxyAuth => {
                "standalone_sftp_secondary.upstream_proxy_auth"
            }
            Self::SerialDataBits => "serial_data_bits",
            Self::SerialStopBits => "serial_stop_bits",
            Self::SerialParity => "serial_parity",
            Self::SerialFlowControl => "serial_flow_control",
            Self::TerminalEncoding => "terminal.encoding",
            Self::TerminalEmulationMode => "terminal.emulation_mode",
            Self::TerminalBackspaceSequence => "terminal.backspace_sequence",
            Self::TerminalDeleteSequence => "terminal.delete_sequence",
            Self::TelnetInputLineEnding => "telnet_input_line_ending",
            Self::TelnetOutputLineEnding => "telnet_output_line_ending",
            Self::ContainerPodContainer => "container.pod_container",
            Self::BleInputLineEnding => "ble.input_line_ending",
            Self::BleOutputLineEnding => "ble.output_line_ending",
            Self::BleSendMode => "ble.send_mode",
            Self::BleDisplayMode => "ble.display_mode",
            Self::TerminalSemanticScheme => "terminal.semantic_scheme",
            Self::TerminalHighlightRuleSet => "terminal.highlight_rule_set",
            Self::TerminalSessionLogPolicy => "terminal.session_log_policy",
            Self::TerminalBellPolicy => "terminal.bell_policy",
            _ => "",
        }
    }
}

#[cfg(target_family = "wasm")]
impl NewConnectionForm {
    pub(crate) fn mixed(&self, _: &str) -> bool {
        false
    }
    pub(crate) fn batch_changed(&self, _: &str) -> bool {
        false
    }
    pub(crate) fn assign(&mut self, _: &'static str) {}
    pub(crate) fn undo_batch(&mut self, _: &str) {}
}

impl NewConnectionForm {
    pub(crate) const VIDEO_DECODE: &str = "remote_desktop_session_options.video_decode";
    pub(crate) const DEFAULT_RESOLUTION: &str =
        "remote_desktop_session_options.display.default_resolution";
    pub(crate) const MODIFIER_PRESET: &str =
        "remote_desktop_session_options.keyboard.modifier_preset";

    pub(crate) fn select_appearance_icon(&mut self, icon: &str) {
        self.assign("icon");
        icon.clone_into(&mut self.icon);
        if self.transport == NewConnectionTransport::Ssh {
            self.icon_picker_expanded = false;
        }
        clear_connection_selection(self);
    }

    pub(crate) fn select_video_decode(
        &mut self,
        choice: Option<oxideterm_remote_desktop::VideoDecodePreference>,
    ) {
        self.assign(Self::VIDEO_DECODE);
        self.remote_desktop_session_options.video_decode = choice;
    }

    pub(crate) fn select_default_resolution(
        &mut self,
        choice: Option<oxideterm_remote_desktop::RemoteDesktopSize>,
    ) {
        self.assign(Self::DEFAULT_RESOLUTION);
        self.remote_desktop_session_options
            .display
            .default_resolution = choice;
    }

    pub(crate) fn select_modifier_preset(
        &mut self,
        choice: Option<oxideterm_remote_desktop::RemoteDesktopModifierPreset>,
    ) {
        self.assign(Self::MODIFIER_PRESET);
        self.remote_desktop_session_options.keyboard.modifier_preset = choice;
    }
}

impl ConnectionFormView {
    pub(super) fn batch_mode(&self, cx: &App) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            self.connection_form_state(cx)
                .form
                .as_ref()
                .is_some_and(|f| f.batch_edit.is_some())
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = cx;
            false
        }
    }

    pub(super) fn batch_footer(&self, cx: &App) -> Option<(String, String, bool)> {
        #[cfg(not(target_family = "wasm"))]
        {
            let f = self.connection_form_state(cx).form.as_ref()?;
            Some((
                f.batch_label(&self.i18n, "sessionManager.batch.edit_title")?,
                f.batch_label(&self.i18n, "sessionManager.batch.save")?,
                f.pending || f.batch_changes().is_empty(),
            ))
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = cx;
            None
        }
    }

    pub(super) fn mixed(&self, key: &str, cx: &App) -> bool {
        self.connection_form_state(cx)
            .form
            .as_ref()
            .is_some_and(|f| f.mixed(key))
    }

    pub(super) fn batch_placeholder(
        &self,
        field: NewConnectionField,
        placeholder: String,
        cx: &App,
    ) -> String {
        if self.mixed(field.batch_key(), cx) {
            self.i18n.t("sessionManager.batch.mixed")
        } else {
            placeholder
        }
    }

    pub(super) fn batch_reset(
        &self,
        key: &'static str,
        clear: bool,
        cx: &App,
    ) -> Option<AnyElement> {
        let f = self.connection_form_state(cx).form.as_ref()?;
        let changed = f.batch_changed(key);
        if !changed && !(clear && f.mixed(key)) {
            return None;
        }
        let owner = self.flow.clone();
        Some(
            div()
                .debug_selector(move || format!("batch-reset-{key}"))
                .flex_none()
                .flex()
                .items_center()
                .cursor_pointer()
                .p_1()
                .child(Self::render_lucide_icon(
                    if changed {
                        LucideIcon::Undo2
                    } else {
                        LucideIcon::X
                    },
                    14.,
                    rgb(self.tokens.ui.accent),
                ))
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cx.stop_propagation();
                    owner.update(cx, |s| {
                        s.close_select();
                        if let Some(f) = s.form.as_mut() {
                            if changed {
                                f.undo_batch(key)
                            } else {
                                f.assign(key)
                            }
                        }
                    });
                })
                .into_any_element(),
        )
    }

    pub(super) fn batch_segmented_label(
        &self,
        key: &'static str,
        label: String,
        cx: &App,
    ) -> AnyElement {
        let Some(reset) = self.batch_reset(key, false, cx) else {
            return label.into_any_element();
        };
        div()
            .flex()
            .items_center()
            .gap_1()
            .child(label)
            .child(reset)
            .into_any_element()
    }

    pub(super) fn batch_input(
        &self,
        input: AnyElement,
        field: NewConnectionField,
        cx: &App,
    ) -> AnyElement {
        let key = field.batch_key();
        let clear = matches!(
            key,
            "notes"
                | "local_executable"
                | "local_args"
                | "local_cwd"
                | "pre_connect_command"
                | "post_connect_command"
                | "default_project_directory"
                | "sftp_initial_remote_path"
                | "standalone_sftp_secondary.initial_remote_path"
                | "rdp_domain"
                | "identity_agent"
                | "upstream_proxy_no_proxy"
                | "upstream_proxy_username"
                | "mosh_locale"
                | "mosh_udp_host"
                | "mosh_udp_port"
                | "et_host_override"
                | "et_tunnels"
                | "et_reverse_tunnels"
                | "container.exec_user"
                | "container.exec_workdir"
                | "container.shell"
                | "terminal.term_type"
                | "gssapi_server_identity"
                | "remote_desktop_session_options.rdp.alternate_shell"
                | "remote_desktop_session_options.rdp.work_dir"
        );
        let Some(reset) = self.batch_reset(key, clear, cx) else {
            return input;
        };
        div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .child(div().flex_1().min_w_0().child(input))
            .child(reset)
            .into_any_element()
    }

    pub(super) fn replace_group(
        &self,
        key: &'static str,
        title: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        div()
            .w_full()
            .min_h(px(36.))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .child(div().flex_1().min_w_0().child(title))
            .child(
                div()
                    .text_color(rgb(theme.text_muted))
                    .child(self.i18n.t("sessionManager.batch.configs")),
            )
            .child(
                div()
                    .cursor_pointer()
                    .text_color(rgb(theme.accent))
                    .child(self.i18n.t("sessionManager.batch.configure"))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.close_new_connection_select(cx);
                            this.update_connection_form_state(cx, |s| {
                                if let Some(f) = s.form.as_mut() {
                                    f.assign(key);
                                    f.field_focused = false;
                                    clear_connection_selection(f);
                                    match key {
                                        "login_editor" => f.active_drawer = Some(
                                            crate::form_state::ConnectionFormDrawer::LoginActions,
                                        ),
                                        "proxy_hops" => f.proxy_chain_expanded = true,
                                        _ => {
                                            f.standalone_sftp_secondary.proxy_chain_expanded = true
                                        }
                                    }
                                }
                            });
                            if key == "login_editor" {
                                this.reset_studio_form_scroll();
                            }
                            cx.stop_propagation();
                        }),
                    ),
            )
            .child(Self::render_lucide_icon(
                LucideIcon::ChevronRight,
                14.,
                rgb(theme.text_muted),
            ))
            .into_any_element()
    }
}
