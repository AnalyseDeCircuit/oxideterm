use oxideterm_editor_core::utf16::{byte_index_for_utf16, replace_utf16};
use zeroize::Zeroize;

use crate::{
    ConnectionFormState, NewConnectionField, NewConnectionForm,
    form_state::restore_saved_password_placeholder_if_empty,
    form_state::{password_draft_mut, refresh_connection_timeout_seconds},
};

pub(crate) fn protected(f: NewConnectionField) -> bool {
    use NewConnectionField::*;
    f.is_secret() || matches!(f, ProxyCommand | StandaloneSftpSecondaryProxyCommand)
}

pub(crate) fn replace_secret_range(value: &mut String, start: usize, end: usize, text: &str) {
    // In-place growth can free an allocation that still contains credential bytes.
    let mut next = zeroize::Zeroizing::new(String::with_capacity(
        value.len() - (end - start) + text.len(),
    ));
    next.push_str(&value[..start]);
    next.push_str(text);
    next.push_str(&value[end..]);
    std::mem::swap(value, &mut *next);
}

pub(crate) fn single_line_form_text(
    field: NewConnectionField,
    text: &str,
) -> zeroize::Zeroizing<String> {
    let separator = match field {
        NewConnectionField::EtTunnels | NewConnectionField::EtReverseTunnels => ", ",
        _ => " ",
    };
    zeroize::Zeroizing::new(text.lines().collect::<Vec<_>>().join(separator))
}
pub(crate) fn replace_text(
    state: &mut ConnectionFormState,
    field: NewConnectionField,
    replacement_range: Option<std::ops::Range<usize>>,
    text: &str,
) -> bool {
    let normalized_tunnels;
    let text = if matches!(
        field,
        NewConnectionField::EtTunnels | NewConnectionField::EtReverseTunnels
    ) && text.contains(['\r', '\n'])
    {
        // Keep the single-line display and UTF-16 caret offsets aligned for desktop IME paste.
        normalized_tunnels = text.replace("\r\n", ", ").replace(['\r', '\n'], ",");
        normalized_tunnels.as_str()
    } else {
        text
    };
    let editing_saved = state.saved_connection_source_id().is_some()
        && state.saved_connection_prompt_action.is_none();
    let Some(form) = state.form.as_mut() else {
        return false;
    };
    if !text.is_empty() && !protected(field) {
        form.assign(field.batch_key());
    }
    if form.selected_field == Some(field) && replacement_range.is_none() {
        // A revealed password may own the old allocation; scrub before replacement.
        connection_field_value_mut(form, field).zeroize();
    }
    let value = connection_field_value_mut(form, field);
    if protected(field) {
        let (start, end) = replacement_range
            .map(|r| {
                (
                    byte_index_for_utf16(value, r.start),
                    byte_index_for_utf16(value, r.end),
                )
            })
            .unwrap_or((value.len(), value.len()));
        replace_secret_range(value, start, end, text);
    } else {
        replace_utf16(value, replacement_range, text);
    }

    if field == NewConnectionField::Password {
        restore_saved_password_placeholder_if_empty(form, editing_saved);
    }
    form.selected_field = None;
    form.error = None;
    refresh_connection_timeout_seconds(form, field);

    true
}

pub(crate) fn field_value(form: &NewConnectionForm, field: NewConnectionField) -> Option<&str> {
    Some(match field {
        NewConnectionField::Name => &form.name,
        NewConnectionField::LocalExecutable => &form.local_executable,
        NewConnectionField::LocalArgs => &form.local_args,
        NewConnectionField::LocalCwd => &form.local_cwd,
        NewConnectionField::SqlitePath => &form.sqlite_path,
        NewConnectionField::Host => &form.host,
        NewConnectionField::TunnelTargetHost => &form.tunnel_target_host,
        NewConnectionField::TunnelTargetPort => &form.tunnel_target_port,
        NewConnectionField::Port => &form.port,
        NewConnectionField::Username => &form.username,
        NewConnectionField::RdpDomain => &form.rdp_domain,
        NewConnectionField::VncRouteAddress => {
            &form.remote_desktop_session_options.vnc.route_address
        }
        NewConnectionField::VncRepeaterId => &form.remote_desktop_session_options.vnc.repeater_id,
        NewConnectionField::RdpAlternateShell => {
            &form.remote_desktop_session_options.rdp.alternate_shell
        }
        NewConnectionField::RdpWorkDir => &form.remote_desktop_session_options.rdp.work_dir,
        NewConnectionField::SpiceTlsPort => &form.spice_tls_port_text,
        NewConnectionField::SpiceHostSubject => {
            &form.remote_desktop_session_options.spice.host_subject
        }
        NewConnectionField::SpiceTlsCiphers => {
            &form.remote_desktop_session_options.spice.tls_ciphers
        }
        NewConnectionField::SpiceProxy => &form.remote_desktop_session_options.spice.proxy,
        NewConnectionField::Password => &form.password,
        NewConnectionField::KeyPath => &form.key_path,
        NewConnectionField::ManagedKeyId => &form.managed_key_id,
        NewConnectionField::CertPath => &form.cert_path,
        NewConnectionField::Passphrase => &form.passphrase,
        NewConnectionField::GssapiServerIdentity => &form.gssapi_server_identity,
        NewConnectionField::IdentityAgent => &form.identity_agent,
        NewConnectionField::Group => &form.group,
        NewConnectionField::Notes => &form.notes,
        NewConnectionField::SshTerm => form.terminal.term_type.as_deref().unwrap_or(""),
        NewConnectionField::PostConnectCommand => &form.post_connect_command,
        #[cfg(not(target_family = "wasm"))]
        NewConnectionField::LoginExpect => &form.login_editor.current().expect,
        #[cfg(not(target_family = "wasm"))]
        NewConnectionField::LoginPreviousPattern => {
            &form.login_editor.current().history.matcher.pattern
        }
        #[cfg(not(target_family = "wasm"))]
        NewConnectionField::LoginPreviousLines => &form.login_editor.current().lookback,
        #[cfg(not(target_family = "wasm"))]
        NewConnectionField::LoginText => &form.login_editor.current().text,
        #[cfg(not(target_family = "wasm"))]
        NewConnectionField::LoginTimeout => &form.login_editor.timeout,
        NewConnectionField::DefaultProjectDirectory => &form.default_project_directory,
        NewConnectionField::PreConnectCommand => &form.pre_connect_command,
        NewConnectionField::ProxyCommand => &form.proxy_command,
        NewConnectionField::UpstreamProxyHost => &form.upstream_proxy_host,
        NewConnectionField::UpstreamProxyPort => &form.upstream_proxy_port,
        NewConnectionField::UpstreamProxyNoProxy => &form.upstream_proxy_no_proxy,
        NewConnectionField::UpstreamProxyUsername => &form.upstream_proxy_username,
        NewConnectionField::UpstreamProxyPassword => &form.upstream_proxy_password,
        NewConnectionField::Color => &form.color,
        NewConnectionField::IconBackgroundColor => &form.icon_background_color,
        NewConnectionField::SerialPortPath => &form.serial_port_path,
        NewConnectionField::SerialBaudRate => &form.serial_baud_rate,
        NewConnectionField::SerialProfileName => &form.serial_profile_name,
        NewConnectionField::ContainerShell => &form.container.shell,
        NewConnectionField::ContainerCommand => &form.container.custom_command,
        NewConnectionField::ContainerDebugImage => &form.container.debug_image,
        NewConnectionField::ContainerUser => &form.container.exec_user,
        NewConnectionField::ContainerWorkdir => &form.container.exec_workdir,
        NewConnectionField::TelnetProfileName => &form.telnet_profile_name,
        NewConnectionField::BleProfileName => &form.ble.profile_name,
        NewConnectionField::BleMtu => &form.ble.mtu,
        NewConnectionField::MoshServerExecutable => &form.mosh_server_executable,
        NewConnectionField::MoshUdpHost => &form.mosh_udp_host,
        NewConnectionField::MoshUdpPort => &form.mosh_udp_port,
        NewConnectionField::MoshLocale => &form.mosh_locale,
        NewConnectionField::EtPort => &form.et_port,
        NewConnectionField::EtHostOverride => &form.et_host_override,
        NewConnectionField::EtServerExecutable => &form.et_server_executable,
        NewConnectionField::EtServerFifo => &form.et_server_fifo,
        NewConnectionField::EtDisconnectTimeout => &form.et_disconnect_timeout_secs,
        NewConnectionField::EtTunnels => &form.et_tunnels,
        NewConnectionField::EtReverseTunnels => &form.et_reverse_tunnels,
        NewConnectionField::EtJumphostHost => &form.et_jumphost_host,
        NewConnectionField::EtJumphostSshPort => &form.et_jumphost_ssh_port,
        NewConnectionField::EtJumphostEtPort => &form.et_jumphost_et_port,
        NewConnectionField::EtJumphostUsername => &form.et_jumphost_username,
        NewConnectionField::EtJumphostPassword => &form.et_jumphost_password,
        NewConnectionField::EtJumphostKeyPath => &form.et_jumphost_key_path,
        NewConnectionField::EtJumphostKeyPassphrase => &form.et_jumphost_key_passphrase,
        NewConnectionField::EtJumphostServerExecutable => &form.et_jumphost_server_executable,
        NewConnectionField::EtJumphostServerFifo => &form.et_jumphost_server_fifo,
        NewConnectionField::InitialRemotePath => &form.sftp_initial_remote_path,
        NewConnectionField::ConnectTimeoutSeconds => &form.connect_timeout_seconds_text,
        NewConnectionField::KeepAliveIntervalSeconds => &form.keep_alive_interval_seconds_text,
        NewConnectionField::KeepAliveCountMax => &form.keep_alive_count_max_text,
        NewConnectionField::StandaloneSftpSecondaryHost => &form.standalone_sftp_secondary.host,
        NewConnectionField::StandaloneSftpSecondaryPort => &form.standalone_sftp_secondary.port,
        NewConnectionField::StandaloneSftpSecondaryUsername => {
            &form.standalone_sftp_secondary.username
        }
        NewConnectionField::StandaloneSftpSecondaryPassword => {
            &form.standalone_sftp_secondary.password
        }
        NewConnectionField::StandaloneSftpSecondaryKeyPath => {
            &form.standalone_sftp_secondary.key_path
        }
        NewConnectionField::StandaloneSftpSecondaryManagedKeyId => {
            &form.standalone_sftp_secondary.managed_key_id
        }
        NewConnectionField::StandaloneSftpSecondaryCertPath => {
            &form.standalone_sftp_secondary.cert_path
        }
        NewConnectionField::StandaloneSftpSecondaryPassphrase => {
            &form.standalone_sftp_secondary.passphrase
        }
        NewConnectionField::StandaloneSftpSecondaryGssapiServerIdentity => {
            &form.standalone_sftp_secondary.gssapi_server_identity
        }
        NewConnectionField::StandaloneSftpSecondaryIdentityAgent => {
            &form.standalone_sftp_secondary.identity_agent
        }
        NewConnectionField::StandaloneSftpSecondaryInitialRemotePath => {
            &form.standalone_sftp_secondary.initial_remote_path
        }
        NewConnectionField::StandaloneSftpSecondaryConnectTimeoutSeconds => {
            &form.standalone_sftp_secondary.connect_timeout_seconds_text
        }
        NewConnectionField::StandaloneSftpSecondaryProxyCommand => {
            &form.standalone_sftp_secondary.proxy_command
        }
        NewConnectionField::StandaloneSftpSecondaryUpstreamProxyHost => {
            &form.standalone_sftp_secondary.upstream_proxy_host
        }
        NewConnectionField::StandaloneSftpSecondaryUpstreamProxyPort => {
            &form.standalone_sftp_secondary.upstream_proxy_port
        }
        NewConnectionField::StandaloneSftpSecondaryUpstreamProxyNoProxy => {
            &form.standalone_sftp_secondary.upstream_proxy_no_proxy
        }
        NewConnectionField::StandaloneSftpSecondaryUpstreamProxyUsername => {
            &form.standalone_sftp_secondary.upstream_proxy_username
        }
        NewConnectionField::StandaloneSftpSecondaryUpstreamProxyPassword => {
            &form.standalone_sftp_secondary.upstream_proxy_password
        }
        NewConnectionField::JumpHost => &form.jump_server_form.as_ref()?.host,
        NewConnectionField::JumpPort => &form.jump_server_form.as_ref()?.port,
        NewConnectionField::JumpUsername => &form.jump_server_form.as_ref()?.username,
        NewConnectionField::JumpPassword => &form.jump_server_form.as_ref()?.password,
        NewConnectionField::JumpKeyPath => &form.jump_server_form.as_ref()?.key_path,
        NewConnectionField::JumpManagedKeyId => &form.jump_server_form.as_ref()?.managed_key_id,
        NewConnectionField::JumpCertPath => &form.jump_server_form.as_ref()?.cert_path,
        NewConnectionField::JumpPassphrase => &form.jump_server_form.as_ref()?.passphrase,
        NewConnectionField::JumpGssapiServerIdentity => {
            &form.jump_server_form.as_ref()?.gssapi_server_identity
        }
        NewConnectionField::JumpIdentityAgent => &form.jump_server_form.as_ref()?.identity_agent,
    })
}

fn connection_field_value_mut(
    form: &mut NewConnectionForm,
    field: NewConnectionField,
) -> &mut String {
    form.unbind_credential_before_endpoint_edit(field);
    match field {
        NewConnectionField::Name => &mut form.name,
        NewConnectionField::LocalExecutable => &mut form.local_executable,
        NewConnectionField::LocalArgs => &mut form.local_args,
        NewConnectionField::LocalCwd => &mut form.local_cwd,
        NewConnectionField::SqlitePath => &mut form.sqlite_path,
        NewConnectionField::Host => &mut form.host,
        NewConnectionField::TunnelTargetHost => &mut form.tunnel_target_host,
        NewConnectionField::TunnelTargetPort => &mut form.tunnel_target_port,
        NewConnectionField::Port => &mut form.port,
        NewConnectionField::Username => &mut form.username,
        NewConnectionField::RdpDomain => &mut form.rdp_domain,
        NewConnectionField::VncRouteAddress => {
            &mut form.remote_desktop_session_options.vnc.route_address
        }
        NewConnectionField::VncRepeaterId => {
            &mut form.remote_desktop_session_options.vnc.repeater_id
        }
        NewConnectionField::RdpAlternateShell => {
            &mut form.remote_desktop_session_options.rdp.alternate_shell
        }
        NewConnectionField::RdpWorkDir => &mut form.remote_desktop_session_options.rdp.work_dir,
        NewConnectionField::SpiceTlsPort => &mut form.spice_tls_port_text,
        NewConnectionField::SpiceHostSubject => {
            &mut form.remote_desktop_session_options.spice.host_subject
        }
        NewConnectionField::SpiceTlsCiphers => {
            &mut form.remote_desktop_session_options.spice.tls_ciphers
        }
        NewConnectionField::SpiceProxy => &mut form.remote_desktop_session_options.spice.proxy,
        NewConnectionField::Password => password_draft_mut(form),
        NewConnectionField::KeyPath => &mut form.key_path,
        NewConnectionField::ManagedKeyId => &mut form.managed_key_id,
        NewConnectionField::CertPath => &mut form.cert_path,
        NewConnectionField::Passphrase => &mut form.passphrase,
        NewConnectionField::GssapiServerIdentity => &mut form.gssapi_server_identity,
        NewConnectionField::IdentityAgent => &mut form.identity_agent,
        NewConnectionField::Group => &mut form.group,
        NewConnectionField::Notes => &mut form.notes,
        NewConnectionField::SshTerm => form.terminal.term_type.get_or_insert_default(),
        NewConnectionField::PostConnectCommand => &mut form.post_connect_command,
        #[cfg(not(target_family = "wasm"))]
        NewConnectionField::LoginExpect => &mut form.login_editor.current_mut().expect,
        #[cfg(not(target_family = "wasm"))]
        NewConnectionField::LoginPreviousPattern => {
            &mut form.login_editor.current_mut().history.matcher.pattern
        }
        #[cfg(not(target_family = "wasm"))]
        NewConnectionField::LoginPreviousLines => &mut form.login_editor.current_mut().lookback,
        #[cfg(not(target_family = "wasm"))]
        NewConnectionField::LoginText => &mut form.login_editor.current_mut().text,
        #[cfg(not(target_family = "wasm"))]
        NewConnectionField::LoginTimeout => &mut form.login_editor.timeout,
        NewConnectionField::DefaultProjectDirectory => &mut form.default_project_directory,
        NewConnectionField::PreConnectCommand => &mut form.pre_connect_command,
        NewConnectionField::ProxyCommand => &mut form.proxy_command,
        NewConnectionField::UpstreamProxyHost => &mut form.upstream_proxy_host,
        NewConnectionField::UpstreamProxyPort => &mut form.upstream_proxy_port,
        NewConnectionField::UpstreamProxyNoProxy => &mut form.upstream_proxy_no_proxy,
        NewConnectionField::UpstreamProxyUsername => &mut form.upstream_proxy_username,
        NewConnectionField::UpstreamProxyPassword => &mut form.upstream_proxy_password,
        NewConnectionField::Color => &mut form.color,
        NewConnectionField::IconBackgroundColor => &mut form.icon_background_color,
        NewConnectionField::SerialPortPath => &mut form.serial_port_path,
        NewConnectionField::SerialBaudRate => &mut form.serial_baud_rate,
        NewConnectionField::SerialProfileName => &mut form.serial_profile_name,
        NewConnectionField::ContainerShell => &mut form.container.shell,
        NewConnectionField::ContainerCommand => &mut form.container.custom_command,
        NewConnectionField::ContainerDebugImage => &mut form.container.debug_image,
        NewConnectionField::ContainerUser => &mut form.container.exec_user,
        NewConnectionField::ContainerWorkdir => &mut form.container.exec_workdir,
        NewConnectionField::TelnetProfileName => &mut form.telnet_profile_name,
        NewConnectionField::BleProfileName => &mut form.ble.profile_name,
        NewConnectionField::BleMtu => &mut form.ble.mtu,
        NewConnectionField::MoshServerExecutable => &mut form.mosh_server_executable,
        NewConnectionField::MoshUdpHost => &mut form.mosh_udp_host,
        NewConnectionField::MoshUdpPort => &mut form.mosh_udp_port,
        NewConnectionField::MoshLocale => &mut form.mosh_locale,
        NewConnectionField::EtPort => &mut form.et_port,
        NewConnectionField::EtHostOverride => &mut form.et_host_override,
        NewConnectionField::EtServerExecutable => &mut form.et_server_executable,
        NewConnectionField::EtServerFifo => &mut form.et_server_fifo,
        NewConnectionField::EtDisconnectTimeout => &mut form.et_disconnect_timeout_secs,
        NewConnectionField::EtTunnels => &mut form.et_tunnels,
        NewConnectionField::EtReverseTunnels => &mut form.et_reverse_tunnels,
        NewConnectionField::EtJumphostHost => &mut form.et_jumphost_host,
        NewConnectionField::EtJumphostSshPort => &mut form.et_jumphost_ssh_port,
        NewConnectionField::EtJumphostEtPort => &mut form.et_jumphost_et_port,
        NewConnectionField::EtJumphostUsername => &mut form.et_jumphost_username,
        NewConnectionField::EtJumphostPassword => &mut form.et_jumphost_password,
        NewConnectionField::EtJumphostKeyPath => &mut form.et_jumphost_key_path,
        NewConnectionField::EtJumphostKeyPassphrase => &mut form.et_jumphost_key_passphrase,
        NewConnectionField::EtJumphostServerExecutable => &mut form.et_jumphost_server_executable,
        NewConnectionField::EtJumphostServerFifo => &mut form.et_jumphost_server_fifo,
        NewConnectionField::InitialRemotePath => &mut form.sftp_initial_remote_path,
        NewConnectionField::ConnectTimeoutSeconds => &mut form.connect_timeout_seconds_text,
        NewConnectionField::KeepAliveIntervalSeconds => &mut form.keep_alive_interval_seconds_text,
        NewConnectionField::KeepAliveCountMax => &mut form.keep_alive_count_max_text,
        NewConnectionField::StandaloneSftpSecondaryHost => &mut form.standalone_sftp_secondary.host,
        NewConnectionField::StandaloneSftpSecondaryPort => &mut form.standalone_sftp_secondary.port,
        NewConnectionField::StandaloneSftpSecondaryUsername => {
            &mut form.standalone_sftp_secondary.username
        }
        NewConnectionField::StandaloneSftpSecondaryPassword => {
            &mut form.standalone_sftp_secondary.password
        }
        NewConnectionField::StandaloneSftpSecondaryKeyPath => {
            &mut form.standalone_sftp_secondary.key_path
        }
        NewConnectionField::StandaloneSftpSecondaryManagedKeyId => {
            &mut form.standalone_sftp_secondary.managed_key_id
        }
        NewConnectionField::StandaloneSftpSecondaryCertPath => {
            &mut form.standalone_sftp_secondary.cert_path
        }
        NewConnectionField::StandaloneSftpSecondaryPassphrase => {
            &mut form.standalone_sftp_secondary.passphrase
        }
        NewConnectionField::StandaloneSftpSecondaryGssapiServerIdentity => {
            &mut form.standalone_sftp_secondary.gssapi_server_identity
        }
        NewConnectionField::StandaloneSftpSecondaryIdentityAgent => {
            &mut form.standalone_sftp_secondary.identity_agent
        }
        NewConnectionField::StandaloneSftpSecondaryInitialRemotePath => {
            &mut form.standalone_sftp_secondary.initial_remote_path
        }
        NewConnectionField::StandaloneSftpSecondaryConnectTimeoutSeconds => {
            &mut form.standalone_sftp_secondary.connect_timeout_seconds_text
        }
        NewConnectionField::StandaloneSftpSecondaryProxyCommand => {
            &mut form.standalone_sftp_secondary.proxy_command
        }
        NewConnectionField::StandaloneSftpSecondaryUpstreamProxyHost => {
            &mut form.standalone_sftp_secondary.upstream_proxy_host
        }
        NewConnectionField::StandaloneSftpSecondaryUpstreamProxyPort => {
            &mut form.standalone_sftp_secondary.upstream_proxy_port
        }
        NewConnectionField::StandaloneSftpSecondaryUpstreamProxyNoProxy => {
            &mut form.standalone_sftp_secondary.upstream_proxy_no_proxy
        }
        NewConnectionField::StandaloneSftpSecondaryUpstreamProxyUsername => {
            &mut form.standalone_sftp_secondary.upstream_proxy_username
        }
        NewConnectionField::StandaloneSftpSecondaryUpstreamProxyPassword => {
            &mut form.standalone_sftp_secondary.upstream_proxy_password
        }
        NewConnectionField::JumpHost => {
            &mut form
                .jump_server_form
                .as_mut()
                .expect("jump host field without jump form")
                .host
        }
        NewConnectionField::JumpPort => {
            &mut form
                .jump_server_form
                .as_mut()
                .expect("jump port field without jump form")
                .port
        }
        NewConnectionField::JumpUsername => {
            &mut form
                .jump_server_form
                .as_mut()
                .expect("jump username field without jump form")
                .username
        }
        NewConnectionField::JumpPassword => {
            &mut form
                .jump_server_form
                .as_mut()
                .expect("jump password field without jump form")
                .password
        }
        NewConnectionField::JumpKeyPath => {
            &mut form
                .jump_server_form
                .as_mut()
                .expect("jump key path field without jump form")
                .key_path
        }
        NewConnectionField::JumpManagedKeyId => {
            &mut form
                .jump_server_form
                .as_mut()
                .expect("jump managed key field without jump form")
                .managed_key_id
        }
        NewConnectionField::JumpCertPath => {
            &mut form
                .jump_server_form
                .as_mut()
                .expect("jump cert path field without jump form")
                .cert_path
        }
        NewConnectionField::JumpPassphrase => {
            &mut form
                .jump_server_form
                .as_mut()
                .expect("jump passphrase field without jump form")
                .passphrase
        }
        NewConnectionField::JumpGssapiServerIdentity => {
            &mut form
                .jump_server_form
                .as_mut()
                .expect("jump Kerberos server field without jump form")
                .gssapi_server_identity
        }
        NewConnectionField::JumpIdentityAgent => {
            &mut form
                .jump_server_form
                .as_mut()
                .expect("jump identity agent field without jump form")
                .identity_agent
        }
    }
}
