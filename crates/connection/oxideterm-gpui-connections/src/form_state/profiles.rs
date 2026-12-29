use super::*;
use std::collections::HashSet;

pub fn duplicate_connection_template_name<'a>(
    source_name: &str,
    existing_names: impl IntoIterator<Item = &'a str>,
) -> String {
    let occupied_names = existing_names
        .into_iter()
        .map(|name| name.trim().to_lowercase())
        .collect::<HashSet<_>>();
    let base_name = duplicate_template_base_name(source_name);

    // Match the Tauri duplicate-template flow: the first candidate is
    // "<name> Copy", then numbered copies are appended until the draft is unique.
    for copy_index in 1usize.. {
        let candidate = if copy_index == 1 {
            format!("{base_name} Copy")
        } else {
            format!("{base_name} Copy {copy_index}")
        };
        if !occupied_names.contains(&candidate.to_lowercase()) {
            return candidate;
        }
    }
    unreachable!("unbounded duplicate-name search must eventually find a free name")
}

fn duplicate_template_base_name(source_name: &str) -> String {
    let trimmed = source_name.trim();
    let stripped = if let Some(base_name) = trimmed.strip_suffix(" Copy") {
        base_name.trim()
    } else if let Some((base_name, copy_index)) = trimmed.rsplit_once(" Copy ") {
        if !copy_index.is_empty() && copy_index.chars().all(|ch| ch.is_ascii_digit()) {
            base_name.trim()
        } else {
            trimmed
        }
    } else {
        trimmed
    };
    if stripped.is_empty() {
        "Connection".to_string()
    } else {
        stripped.to_string()
    }
}

#[cfg(not(target_family = "wasm"))]
pub fn form_from_remote_desktop_profile(
    profile: &RemoteDesktopProfile,
    ungrouped_label: String,
) -> NewConnectionForm {
    // Editing carries only the keychain reference; the credential value is never loaded.
    let mut form = NewConnectionForm::default();
    form.pre_connect_command = profile.pre_connect_command.clone().unwrap_or_default();
    form.transport = match profile.protocol {
        oxideterm_remote_desktop::RemoteDesktopProtocol::Rdp => NewConnectionTransport::Rdp,
        oxideterm_remote_desktop::RemoteDesktopProtocol::Vnc => NewConnectionTransport::Vnc,
        oxideterm_remote_desktop::RemoteDesktopProtocol::Spice => NewConnectionTransport::Spice,
    };
    form.name = profile.name.clone();
    form.host = profile.host.clone();
    form.port = profile.port.to_string();
    form.username = profile.username.clone().unwrap_or_default();
    form.rdp_domain = profile.domain.clone().unwrap_or_default();
    form.remote_desktop_read_only = profile.read_only;
    form.remote_desktop_session_options = profile.session_options.clone();
    form.spice_tls_port_text = profile
        .session_options
        .spice
        .tls_port
        .map(|port| port.to_string())
        .unwrap_or_default();
    form.remote_desktop_profile_id = Some(profile.id.clone());
    form.remote_desktop_ssh_gateway_connection_id = profile.ssh_gateway_connection_id.clone();
    apply_saved_upstream_proxy_to_form(&mut form, &profile.upstream_proxy);
    form.saved_password_keychain_id = profile.credential_ref.clone();
    form.empty_password = profile.empty_password;
    form.save_password = profile.credential_ref.is_some();
    form.group = profile.group.clone().unwrap_or(ungrouped_label);
    form.notes = profile.notes.clone().unwrap_or_default();
    form.icon = profile.icon.clone().unwrap_or_default();
    form.color = profile.color.clone().unwrap_or_default();
    form.icon_background_color = profile.icon_background_color.clone().unwrap_or_default();
    form.focused_field = NewConnectionField::Name;
    form
}

#[cfg(not(target_family = "wasm"))]
pub fn form_from_mosh_profile(profile: &MoshProfile, ungrouped_label: String) -> NewConnectionForm {
    // Editing retains only protected-store references and never loads the secret value.
    let mut form = NewConnectionForm::default();
    form.pre_connect_command = profile.pre_connect_command.clone().unwrap_or_default();
    form.transport = NewConnectionTransport::Mosh;
    form.mosh_profile_id = Some(profile.id.clone());
    form.name = profile.name.clone();
    form.host = profile.host.clone();
    form.port = profile.ssh_port.to_string();
    form.username = profile.username.clone();
    form.shared_credential_id = profile.auth.shared_credential_id().map(str::to_owned);
    form.auth_tab = ssh_auth_tab_from_saved_auth(&profile.auth);
    form.saved_password_keychain_id = match profile.auth.conventional_fallback() {
        SavedAuth::Password { keychain_id, .. } => keychain_id.clone(),
        _ => None,
    };
    // Password-profile editors default to persisting a replacement credential.
    form.save_password = matches!(
        profile.auth.conventional_fallback(),
        SavedAuth::Password { .. }
    );
    form.password_loaded = true;
    form.key_path = profile.auth.key_path().unwrap_or_default().to_string();
    form.managed_key_id = profile
        .auth
        .managed_key_id()
        .unwrap_or_default()
        .to_string();
    form.cert_path = profile.auth.cert_path().unwrap_or_default().to_string();
    form.gssapi_enabled = profile.auth.gssapi_options().is_some();
    form.gssapi_server_identity = profile
        .auth
        .gssapi_options()
        .and_then(|(identity, _)| identity.map(ToOwned::to_owned))
        .unwrap_or_default();
    form.gssapi_delegate_credentials = profile
        .auth
        .gssapi_options()
        .is_some_and(|(_, delegate)| delegate);
    form.group = profile.group.clone().unwrap_or(ungrouped_label);
    form.notes = profile.notes.clone().unwrap_or_default();
    form.icon = profile.icon.clone().unwrap_or_default();
    form.color = profile.color.clone().unwrap_or_default();
    form.icon_background_color = profile.icon_background_color.clone().unwrap_or_default();
    form.identity_agent = profile.identity_agent.clone().unwrap_or_default();
    form.agent_available =
        oxideterm_ssh::ssh_agent_available(identity_agent_selector(&form.identity_agent));
    form.legacy_ssh_compatibility = profile.legacy_ssh_compatibility;
    form.ssh_algorithms = profile.ssh_algorithms.clone();
    form.proxy_hops = profile
        .proxy_chain
        .iter()
        .enumerate()
        .map(|(index, hop)| NewConnectionProxyHop::from_saved(index, hop))
        .collect();
    form.proxy_chain_expanded = !form.proxy_hops.is_empty();
    form.mosh_server_executable = profile.server_executable.clone();
    form.default_project_directory = profile
        .default_project_directory
        .clone()
        .unwrap_or_default();
    form.mosh_udp_host = profile.udp_host_override.clone().unwrap_or_default();
    form.mosh_udp_port = match profile.udp_port {
        MoshUdpPortSelection::Automatic => String::new(),
        MoshUdpPortSelection::Fixed { port } => port.to_string(),
        MoshUdpPortSelection::Range { start, end } => format!("{start}:{end}"),
    };
    form.mosh_locale = profile.locale.clone().unwrap_or_default();
    form.mosh_ip_family = profile.ip_family;
    form.mosh_prediction = profile.prediction;
    form.terminal = profile.terminal.clone();
    form.focused_field = NewConnectionField::Name;
    form
}

#[cfg(not(target_family = "wasm"))]
pub fn form_from_et_profile(
    profile: &SavedEtProfile,
    ungrouped_label: String,
) -> NewConnectionForm {
    // Editing retains only protected-store references and never loads the secret value.
    let mut form = NewConnectionForm::default();
    form.pre_connect_command = profile.pre_connect_command.clone().unwrap_or_default();
    form.transport = NewConnectionTransport::Et;
    form.et_profile_id = Some(profile.id.clone());
    form.name = profile.name.clone();
    form.host = profile.host.clone();
    form.port = profile.ssh_port.to_string();
    form.username = profile.username.clone();
    form.auth_tab = ssh_auth_tab_from_saved_auth(&profile.auth);
    form.empty_password = profile.auth.uses_empty_password();
    form.saved_password_keychain_id = match profile.auth.conventional_fallback() {
        SavedAuth::Password { keychain_id, .. } => keychain_id.clone(),
        _ => None,
    };
    // Password-profile editors default to persisting a replacement credential.
    form.save_password = matches!(
        profile.auth.conventional_fallback(),
        SavedAuth::Password { .. }
    );
    form.password_loaded = true;
    form.key_path = profile.auth.key_path().unwrap_or_default().to_string();
    form.managed_key_id = profile
        .auth
        .managed_key_id()
        .unwrap_or_default()
        .to_string();
    form.cert_path = profile.auth.cert_path().unwrap_or_default().to_string();
    form.gssapi_enabled = profile.auth.gssapi_options().is_some();
    form.gssapi_server_identity = profile
        .auth
        .gssapi_options()
        .and_then(|(identity, _)| identity.map(ToOwned::to_owned))
        .unwrap_or_default();
    form.gssapi_delegate_credentials = profile
        .auth
        .gssapi_options()
        .is_some_and(|(_, delegate)| delegate);
    form.group = profile.group.clone().unwrap_or(ungrouped_label);
    form.notes = profile.notes.clone().unwrap_or_default();
    form.icon = profile.icon.clone().unwrap_or_default();
    form.color = profile.color.clone().unwrap_or_default();
    form.icon_background_color = profile.icon_background_color.clone().unwrap_or_default();
    form.identity_agent = profile.identity_agent.clone().unwrap_or_default();
    form.agent_available =
        oxideterm_ssh::ssh_agent_available(identity_agent_selector(&form.identity_agent));
    form.legacy_ssh_compatibility = profile.legacy_ssh_compatibility;
    form.ssh_algorithms = profile.ssh_algorithms.clone();
    form.proxy_hops = profile
        .proxy_chain
        .iter()
        .enumerate()
        .map(|(index, hop)| NewConnectionProxyHop::from_saved(index, hop))
        .collect();
    form.proxy_chain_expanded = !form.proxy_hops.is_empty();
    form.post_connect_command = profile.post_connect_command.clone().unwrap_or_default();
    form.default_project_directory = profile
        .default_project_directory
        .clone()
        .unwrap_or_default();
    form.et_port = profile.et_port.to_string();
    form.et_host_override = profile.et_host_override.clone().unwrap_or_default();
    form.et_server_executable = profile.server_executable.clone();
    form.et_server_fifo = profile.server_fifo.clone().unwrap_or_default();
    form.et_ip_family = profile.ip_family;
    form.et_disconnect_timeout_secs = profile
        .disconnect_timeout_secs
        .map(|secs| secs.to_string())
        .unwrap_or_default();
    form.et_tunnels = format_et_tunnels(&profile.tunnels);
    form.et_reverse_tunnels = format_et_tunnels(&profile.reverse_tunnels);
    if let Some(jump) = &profile.jumphost {
        form.et_jumphost_enabled = true;
        form.et_jumphost_host = jump.host.clone();
        form.et_jumphost_ssh_port = jump.ssh_port.to_string();
        form.et_jumphost_et_port = jump.et_port.to_string();
        form.et_jumphost_username = jump.username.clone();
        form.et_jumphost_auth_tab = ssh_auth_tab_from_saved_auth(&jump.auth);
        form.et_jumphost_saved_password_keychain_id = match jump.auth.conventional_fallback() {
            SavedAuth::Password { keychain_id, .. } => keychain_id.clone(),
            _ => None,
        };
        form.et_jumphost_key_path = jump.auth.key_path().unwrap_or_default().to_string();
        form.et_jumphost_server_executable = jump.server_executable.clone();
        form.et_jumphost_server_fifo = jump.server_fifo.clone().unwrap_or_default();
    }
    form.terminal = profile.terminal.clone();
    form.focused_field = NewConnectionField::Name;
    form
}

pub(crate) fn et_form_port(value: &str) -> Option<u16> {
    value.trim().parse().ok().filter(|port| *port != 0)
}

pub(crate) fn et_form_disconnect_timeout(value: &str) -> Result<Option<u32>, &'static str> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(None);
    }
    value
        .parse()
        .ok()
        .filter(|secs| *secs != 0 && i32::try_from(*secs).is_ok())
        .map(Some)
        .ok_or("et.form.invalid_disconnect_timeout")
}

pub(crate) fn et_form_jumphost_ports(
    form: &NewConnectionForm,
) -> Result<Option<(u16, u16)>, &'static str> {
    if !form.et_jumphost_enabled {
        return Ok(None);
    }
    let required = "et.form.jumphost_required";
    if form.et_jumphost_host.trim().is_empty()
        || form.et_jumphost_username.trim().is_empty()
        || form.et_jumphost_server_executable.trim().is_empty()
    {
        return Err(required);
    }
    if form.et_jumphost_auth_tab == SshAuthTab::SshKey
        && form.et_jumphost_key_path.trim().is_empty()
    {
        return Err("ssh.form.key_path_required");
    }
    let ssh_port = et_form_port(&form.et_jumphost_ssh_port).ok_or(required)?;
    let et_port = et_form_port(&form.et_jumphost_et_port).ok_or("et.form.invalid_et_port")?;
    Ok(Some((ssh_port, et_port)))
}

#[cfg(not(target_family = "wasm"))]
pub fn parse_et_tunnels(value: &str, reverse: bool) -> anyhow::Result<Vec<SavedEtTunnel>> {
    et_tunnel_entries(value)
        .map(|entry| {
            let spec = parse_et_tunnel_entry(entry)?;
            spec.validate(reverse)?;
            let destination = saved_et_tunnel_endpoint(spec.destination);
            Ok(SavedEtTunnel {
                id: uuid::Uuid::new_v4().to_string(),
                // The saved format requires a source. For an allocated reverse socket,
                // the environment variable identifies the rule and the source is unused.
                source: spec
                    .source
                    .map(saved_et_tunnel_endpoint)
                    .unwrap_or_else(|| destination.clone()),
                destination,
                environment_variable: spec.environment_variable,
            })
        })
        .collect()
}

#[cfg(not(target_family = "wasm"))]
fn parse_et_tunnel_entry(
    entry: &str,
) -> Result<oxideterm_et::EtTunnelSpec, oxideterm_et::EtTunnelError> {
    entry.parse().or_else(|error| {
        // Expand the shorthand forms shown in the UI before delegating to ET's parser.
        if entry.starts_with('/')
            && let Some((source, destination)) = entry.split_once(":/")
        {
            return format!("{source} -> /{destination}").parse();
        }
        if let Some((source, destination)) = entry.rsplit_once(':')
            && let Some((_, port)) = source.rsplit_once(':')
            && et_form_port(port).is_some()
            && et_form_port(destination).is_some()
        {
            return format!("{source} -> {destination}").parse();
        }
        Err(error)
    })
}

pub(crate) fn et_tunnel_entries(value: &str) -> impl Iterator<Item = &str> {
    value
        .split([',', '\n'])
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
}

#[cfg(not(target_family = "wasm"))]
pub fn format_et_tunnels(tunnels: &[SavedEtTunnel]) -> String {
    tunnels
        .iter()
        .map(|tunnel| runtime_et_tunnel(tunnel).to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn runtime_et_tunnel(tunnel: &SavedEtTunnel) -> oxideterm_et::EtTunnelSpec {
    fn endpoint(endpoint: &SavedEtTunnelEndpoint) -> oxideterm_et::EtTunnelEndpoint {
        match endpoint {
            SavedEtTunnelEndpoint::Tcp { host, port } => oxideterm_et::EtTunnelEndpoint::Tcp {
                host: host.as_deref().unwrap_or("localhost").to_owned(),
                port: *port,
            },
            SavedEtTunnelEndpoint::Unix { path } => {
                oxideterm_et::EtTunnelEndpoint::Unix { path: path.clone() }
            }
        }
    }
    oxideterm_et::EtTunnelSpec {
        source: tunnel
            .environment_variable
            .is_none()
            .then(|| endpoint(&tunnel.source)),
        destination: endpoint(&tunnel.destination),
        environment_variable: tunnel.environment_variable.clone(),
    }
}

#[cfg(not(target_family = "wasm"))]
fn saved_et_tunnel_endpoint(endpoint: oxideterm_et::EtTunnelEndpoint) -> SavedEtTunnelEndpoint {
    match endpoint {
        oxideterm_et::EtTunnelEndpoint::Tcp { host, port } => SavedEtTunnelEndpoint::Tcp {
            host: (host != "localhost").then_some(host),
            port,
        },
        oxideterm_et::EtTunnelEndpoint::Unix { path } => SavedEtTunnelEndpoint::Unix { path },
    }
}

#[cfg(not(target_family = "wasm"))]
pub fn form_from_sqlite_profile(
    profile: &oxideterm_connections::SqliteProfile,
    ungrouped_label: String,
    duplicate: bool,
) -> NewConnectionForm {
    let mut form = NewConnectionForm::default();
    form.transport = NewConnectionTransport::Sqlite;
    form.sqlite_profile_id = (!duplicate).then(|| profile.id.clone());
    form.name = if duplicate {
        format!("{} (Copy)", profile.name)
    } else {
        profile.name.clone()
    };
    form.group = profile.group.clone().unwrap_or(ungrouped_label);
    form.sqlite_path = profile.path.clone();
    form.tags.clone_from(&profile.tags);
    form.sqlite_read_only = profile.read_only;
    form.notes = profile.notes.clone().unwrap_or_default();
    form.icon = profile.icon.clone().unwrap_or_default();
    form.color = profile.color.clone().unwrap_or_default();
    form.icon_background_color = profile.icon_background_color.clone().unwrap_or_default();
    form.focused_field = NewConnectionField::SqlitePath;
    form
}

#[cfg(not(target_family = "wasm"))]
pub fn form_from_serial_profile(
    profile: &SerialProfile,
    ungrouped_label: String,
) -> NewConnectionForm {
    // The edit form owns only persisted settings; live serial sessions keep their current port.
    let mut form = NewConnectionForm::default();
    form.pre_connect_command = profile.pre_connect_command.clone().unwrap_or_default();
    form.transport = NewConnectionTransport::Serial;
    form.serial_profile_id = Some(profile.id.clone());
    form.serial_profile_name = profile.name.clone();
    form.group = profile.group.clone().unwrap_or(ungrouped_label);
    form.notes = profile.notes.clone().unwrap_or_default();
    form.icon = profile.icon.clone().unwrap_or_default();
    form.color = profile.color.clone().unwrap_or_default();
    form.icon_background_color = profile.icon_background_color.clone().unwrap_or_default();
    form.serial_port_path = profile.port_path.clone();
    form.serial_baud_rate = profile.baud_rate.to_string();
    form.serial_data_bits = profile.data_bits;
    form.serial_stop_bits = profile.stop_bits;
    form.serial_parity = terminal_serial_parity_from_profile(&profile.parity);
    form.serial_flow_control = terminal_serial_flow_from_profile(&profile.flow_control);
    form.terminal = profile.terminal.clone();
    form.focused_field = NewConnectionField::SerialProfileName;
    form
}

#[cfg(not(target_family = "wasm"))]
pub fn form_from_container_profile(
    profile: &oxideterm_connections::ContainerProfile,
    ungrouped_label: String,
) -> NewConnectionForm {
    // The edit form re-selects engine and container asynchronously from the
    // stored profile; pending_* fields carry the match keys into the listing
    // callbacks.
    let mut form = NewConnectionForm::default();
    form.transport = NewConnectionTransport::Container;
    form.serial_profile_name = profile.name.clone();
    form.group = profile.group.clone().unwrap_or(ungrouped_label);
    form.notes = profile.notes.clone().unwrap_or_default();
    form.icon = profile.icon.clone().unwrap_or_default();
    form.color = profile.color.clone().unwrap_or_default();
    form.icon_background_color = profile.icon_background_color.clone().unwrap_or_default();
    form.terminal = profile.terminal.clone();
    form.container.profile_id = Some(profile.id.clone());
    form.container.pending_engine = Some(profile.engine.clone());
    if let oxideterm_docker::EngineTarget::Kube { namespace, .. } = &profile.engine {
        form.container.kube_namespace = namespace.clone();
    }
    form.container.pending_container_name = Some(profile.container_name.clone());
    form.container.pending_pod_container = profile.pod_container.clone();
    form.container.exec_user = profile.user.clone().unwrap_or_default();
    form.container.exec_workdir = profile.working_dir.clone().unwrap_or_default();
    // The container branch renders the profile name via SerialProfileName,
    // the same field submit_container reads back.
    form.focused_field = NewConnectionField::SerialProfileName;
    match &profile.launch {
        oxideterm_docker::ContainerLaunchMode::Shell { shell } => {
            form.container.launch_mode = ContainerFormLaunchMode::Shell;
            form.container.shell = shell.clone().unwrap_or_default();
        }
        oxideterm_docker::ContainerLaunchMode::Command { command } => {
            form.container.launch_mode = ContainerFormLaunchMode::Command;
            form.container.custom_command = command.clone();
        }
        oxideterm_docker::ContainerLaunchMode::Attach => {
            form.container.launch_mode = ContainerFormLaunchMode::Attach;
        }
        oxideterm_docker::ContainerLaunchMode::Logs => {
            form.container.launch_mode = ContainerFormLaunchMode::Logs;
        }
        oxideterm_docker::ContainerLaunchMode::Files => {
            form.container.launch_mode = ContainerFormLaunchMode::Files;
        }
        oxideterm_docker::ContainerLaunchMode::Debug { image } => {
            form.container.launch_mode = ContainerFormLaunchMode::Debug;
            form.container.debug_image = image.clone().unwrap_or_default();
        }
    }
    form
}

#[cfg(not(target_family = "wasm"))]
pub fn apply_saved_upstream_proxy_to_form(
    form: &mut NewConnectionForm,
    policy: &oxideterm_connections::SavedUpstreamProxyPolicy,
) {
    match policy {
        oxideterm_connections::SavedUpstreamProxyPolicy::Direct => {
            form.upstream_proxy_policy = NewConnectionUpstreamProxyPolicy::Direct
        }
        oxideterm_connections::SavedUpstreamProxyPolicy::UseGlobal => {
            form.upstream_proxy_policy = NewConnectionUpstreamProxyPolicy::UseGlobal
        }
        oxideterm_connections::SavedUpstreamProxyPolicy::Custom { proxy } => {
            form.upstream_proxy_policy = NewConnectionUpstreamProxyPolicy::Custom;
            form.upstream_proxy_protocol = proxy.protocol;
            form.upstream_proxy_host = proxy.host.clone();
            form.upstream_proxy_port = proxy.port.to_string();
            form.upstream_proxy_remote_dns = proxy.remote_dns;
            form.upstream_proxy_no_proxy = proxy.no_proxy.clone();
            match &proxy.auth {
                oxideterm_connections::SavedUpstreamProxyAuth::None => {
                    form.upstream_proxy_auth = NewConnectionUpstreamProxyAuth::None
                }
                oxideterm_connections::SavedUpstreamProxyAuth::Password {
                    username,
                    keychain_id,
                    ..
                } => {
                    form.upstream_proxy_auth = NewConnectionUpstreamProxyAuth::Password;
                    form.upstream_proxy_username = username.clone();
                    form.upstream_proxy_password_keychain_id = keychain_id.clone();
                }
            }
        }
    }
}

#[cfg(not(target_family = "wasm"))]
pub fn form_from_telnet_profile(
    profile: &TelnetProfile,
    ungrouped_label: String,
) -> NewConnectionForm {
    // The edit form owns only persisted settings; live Telnet sessions keep their current socket.
    let mut form = NewConnectionForm::default();
    form.pre_connect_command = profile.pre_connect_command.clone().unwrap_or_default();
    form.transport = NewConnectionTransport::Telnet;
    form.telnet_profile_id = Some(profile.id.clone());
    form.telnet_input_line_ending = profile.input_line_ending;
    form.telnet_output_line_ending = profile.output_line_ending;
    apply_saved_upstream_proxy_to_form(&mut form, &profile.upstream_proxy);
    form.telnet_profile_name = profile.name.clone();
    form.group = profile.group.clone().unwrap_or(ungrouped_label);
    form.notes = profile.notes.clone().unwrap_or_default();
    form.icon = profile.icon.clone().unwrap_or_default();
    form.color = profile.color.clone().unwrap_or_default();
    form.icon_background_color = profile.icon_background_color.clone().unwrap_or_default();
    form.host = profile.host.clone();
    form.port = profile.port.to_string();
    form.terminal = profile.terminal.clone();
    form.focused_field = NewConnectionField::TelnetProfileName;
    form
}

#[cfg(not(target_family = "wasm"))]
pub use crate::conversion::{
    terminal_serial_display_mode_from_profile, terminal_serial_flow_from_profile,
    terminal_serial_line_ending_from_profile, terminal_serial_parity_from_profile,
    terminal_serial_runtime_options_from_ble_form,
    terminal_serial_runtime_options_from_ble_profile, terminal_serial_runtime_options_from_profile,
    terminal_serial_send_mode_from_profile, terminal_telnet_line_endings_from_profile,
};

pub fn parse_mosh_udp_port(value: &str) -> anyhow::Result<form_model::MoshUdpPortSelection> {
    let value = value.trim();
    if value.is_empty() {
        return Ok(form_model::MoshUdpPortSelection::Automatic);
    }
    if let Some((start, end)) = value.split_once(':') {
        let start = start.trim().parse::<u16>()?;
        let end = end.trim().parse::<u16>()?;
        if start == 0 || end == 0 || start > end {
            anyhow::bail!("invalid Mosh UDP port range");
        }
        return Ok(form_model::MoshUdpPortSelection::Range { start, end });
    }
    let port = value.parse::<u16>()?;
    if port == 0 {
        anyhow::bail!("invalid Mosh UDP port");
    }
    Ok(form_model::MoshUdpPortSelection::Fixed { port })
}

impl NewConnectionForm {
    pub fn for_transport(transport: NewConnectionTransport) -> Self {
        let mut form = Self::default();
        let previous = form.transport;
        apply_transport_default_port(&mut form, previous, transport);
        apply_transport_default_username(&mut form, previous, transport);
        if matches!(
            transport,
            NewConnectionTransport::Rdp | NewConnectionTransport::Telnet
        ) {
            form.upstream_proxy_policy = NewConnectionUpstreamProxyPolicy::Direct;
        }
        form.transport = transport;
        form
    }
}
