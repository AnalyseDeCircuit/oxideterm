// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

pub(super) fn ble_profile_summary_fields(value: &BleProfile) -> Vec<CloudSyncFieldDiffField> {
    vec![
        field(
            "plugin.cloud_sync.diff_fields.device_name",
            None,
            value.device_name.clone(),
        ),
        field(
            "plugin.cloud_sync.diff_fields.service_uuid",
            None,
            Some(oxideterm_ble::service_display_name_from_str(
                &value.service_uuid,
            )),
        ),
    ]
}

pub(super) fn ble_profile_changed_fields(
    before: &BleProfile,
    after: &BleProfile,
) -> Vec<CloudSyncFieldDiffField> {
    let mut fields = Vec::new();
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.name",
        Some(before.name.clone()),
        Some(after.name.clone()),
    );
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.group",
        before.group.clone(),
        after.group.clone(),
    );
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.device_mac",
        before.device_mac.clone(),
        after.device_mac.clone(),
    );
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.device_name",
        before.device_name.clone(),
        after.device_name.clone(),
    );
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.service_uuid",
        Some(before.service_uuid.clone()),
        Some(after.service_uuid.clone()),
    );
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.mtu",
        before.mtu.map(|mtu| mtu.to_string()),
        after.mtu.map(|mtu| mtu.to_string()),
    );
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.write_without_response",
        Some(before.write_without_response.to_string()),
        Some(after.write_without_response.to_string()),
    );
    fields
}

pub(super) fn ble_profile_merge_fields(
    base: &BleProfile,
    local: &BleProfile,
    remote: &BleProfile,
    effective: &BleProfile,
    conflict_strategy: &ConflictStrategy,
) -> Vec<CloudSyncFieldDiffField> {
    let mut fields = Vec::new();
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.name",
        Some(base.name.clone()),
        Some(local.name.clone()),
        Some(remote.name.clone()),
        Some(effective.name.clone()),
        conflict_strategy,
    );
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.group",
        base.group.clone(),
        local.group.clone(),
        remote.group.clone(),
        effective.group.clone(),
        conflict_strategy,
    );
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.device_mac",
        base.device_mac.clone(),
        local.device_mac.clone(),
        remote.device_mac.clone(),
        effective.device_mac.clone(),
        conflict_strategy,
    );
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.device_name",
        base.device_name.clone(),
        local.device_name.clone(),
        remote.device_name.clone(),
        effective.device_name.clone(),
        conflict_strategy,
    );
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.service_uuid",
        Some(base.service_uuid.clone()),
        Some(local.service_uuid.clone()),
        Some(remote.service_uuid.clone()),
        Some(effective.service_uuid.clone()),
        conflict_strategy,
    );
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.mtu",
        base.mtu.map(|mtu| mtu.to_string()),
        local.mtu.map(|mtu| mtu.to_string()),
        remote.mtu.map(|mtu| mtu.to_string()),
        effective.mtu.map(|mtu| mtu.to_string()),
        conflict_strategy,
    );
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.write_without_response",
        Some(base.write_without_response.to_string()),
        Some(local.write_without_response.to_string()),
        Some(remote.write_without_response.to_string()),
        Some(effective.write_without_response.to_string()),
        conflict_strategy,
    );
    fields
}

pub(super) fn serial_profile_changed_fields(
    before: &SerialProfile,
    after: &SerialProfile,
) -> Vec<CloudSyncFieldDiffField> {
    let mut fields = Vec::new();
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.name",
        Some(before.name.clone()),
        Some(after.name.clone()),
    );
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.group",
        before.group.clone(),
        after.group.clone(),
    );
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.port_path",
        Some(before.port_path.clone()),
        Some(after.port_path.clone()),
    );
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.baud_rate",
        Some(before.baud_rate.to_string()),
        Some(after.baud_rate.to_string()),
    );
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.data_bits",
        Some(before.data_bits.to_string()),
        Some(after.data_bits.to_string()),
    );
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.stop_bits",
        Some(before.stop_bits.to_string()),
        Some(after.stop_bits.to_string()),
    );
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.parity",
        Some(format!("{:?}", before.parity)),
        Some(format!("{:?}", after.parity)),
    );
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.flow_control",
        Some(format!("{:?}", before.flow_control)),
        Some(format!("{:?}", after.flow_control)),
    );
    push_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.connect_on_open",
        Some(before.connect_on_open.to_string()),
        Some(after.connect_on_open.to_string()),
    );
    fields
}

pub(super) fn serial_profile_merge_fields(
    base: &SerialProfile,
    local: &SerialProfile,
    remote: &SerialProfile,
    effective: &SerialProfile,
    conflict_strategy: &ConflictStrategy,
) -> Vec<CloudSyncFieldDiffField> {
    let mut fields = Vec::new();
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.name",
        Some(base.name.clone()),
        Some(local.name.clone()),
        Some(remote.name.clone()),
        Some(effective.name.clone()),
        conflict_strategy,
    );
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.group",
        base.group.clone(),
        local.group.clone(),
        remote.group.clone(),
        effective.group.clone(),
        conflict_strategy,
    );
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.port_path",
        Some(base.port_path.clone()),
        Some(local.port_path.clone()),
        Some(remote.port_path.clone()),
        Some(effective.port_path.clone()),
        conflict_strategy,
    );
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.baud_rate",
        Some(base.baud_rate.to_string()),
        Some(local.baud_rate.to_string()),
        Some(remote.baud_rate.to_string()),
        Some(effective.baud_rate.to_string()),
        conflict_strategy,
    );
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.data_bits",
        Some(base.data_bits.to_string()),
        Some(local.data_bits.to_string()),
        Some(remote.data_bits.to_string()),
        Some(effective.data_bits.to_string()),
        conflict_strategy,
    );
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.stop_bits",
        Some(base.stop_bits.to_string()),
        Some(local.stop_bits.to_string()),
        Some(remote.stop_bits.to_string()),
        Some(effective.stop_bits.to_string()),
        conflict_strategy,
    );
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.parity",
        Some(format!("{:?}", base.parity)),
        Some(format!("{:?}", local.parity)),
        Some(format!("{:?}", remote.parity)),
        Some(format!("{:?}", effective.parity)),
        conflict_strategy,
    );
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.flow_control",
        Some(format!("{:?}", base.flow_control)),
        Some(format!("{:?}", local.flow_control)),
        Some(format!("{:?}", remote.flow_control)),
        Some(format!("{:?}", effective.flow_control)),
        conflict_strategy,
    );
    push_merge_changed(
        &mut fields,
        "plugin.cloud_sync.diff_fields.connect_on_open",
        Some(base.connect_on_open.to_string()),
        Some(local.connect_on_open.to_string()),
        Some(remote.connect_on_open.to_string()),
        Some(effective.connect_on_open.to_string()),
        conflict_strategy,
    );
    fields
}

pub(super) fn serial_profile_summary_fields(value: &SerialProfile) -> Vec<CloudSyncFieldDiffField> {
    vec![
        field(
            "plugin.cloud_sync.diff_fields.port_path",
            None,
            Some(value.port_path.clone()),
        ),
        field(
            "plugin.cloud_sync.diff_fields.baud_rate",
            None,
            Some(value.baud_rate.to_string()),
        ),
    ]
}

/// Renders the engine target as the user-facing launch surface: a Docker
/// engine identifies itself by its socket, kube by profile namespace.
fn container_engine_label(engine: &oxideterm_docker::EngineTarget) -> String {
    match engine {
        oxideterm_docker::EngineTarget::DockerSocket { socket_path } => socket_path.clone(),
        oxideterm_docker::EngineTarget::Kube { context, namespace } => match context {
            Some(context) => format!("kube:{context}:{namespace}"),
            None => format!("kube:{namespace}"),
        },
    }
}

fn container_launch_label(launch: &oxideterm_docker::ContainerLaunchMode) -> String {
    match launch {
        oxideterm_docker::ContainerLaunchMode::Shell { shell } => match shell {
            Some(shell) => format!("shell:{shell}"),
            None => "shell".to_string(),
        },
        oxideterm_docker::ContainerLaunchMode::Command { command } => {
            format!("command:{command}")
        }
        oxideterm_docker::ContainerLaunchMode::Attach => "attach".to_string(),
        oxideterm_docker::ContainerLaunchMode::Logs => "logs".to_string(),
        oxideterm_docker::ContainerLaunchMode::Files => "files".to_string(),
        oxideterm_docker::ContainerLaunchMode::Debug { image } => match image {
            Some(image) => format!("debug:{image}"),
            None => "debug".to_string(),
        },
    }
}

fn profile_entries_changed<const N: usize>(
    before: [(&'static str, Option<String>); N],
    after: [(&'static str, Option<String>); N],
) -> Vec<CloudSyncFieldDiffField> {
    let mut fields = Vec::new();
    for ((label, before_value), (_, after_value)) in before.into_iter().zip(after) {
        push_changed(&mut fields, label, before_value, after_value);
    }
    fields
}

fn profile_entries_merged<const N: usize>(
    base: [(&'static str, Option<String>); N],
    local: [(&'static str, Option<String>); N],
    remote: [(&'static str, Option<String>); N],
    effective: [(&'static str, Option<String>); N],
    conflict_strategy: &ConflictStrategy,
) -> Vec<CloudSyncFieldDiffField> {
    let mut fields = Vec::new();
    for (index, (label, effective_value)) in effective.into_iter().enumerate() {
        push_merge_changed(
            &mut fields,
            label,
            base[index].1.clone(),
            local[index].1.clone(),
            remote[index].1.clone(),
            effective_value,
            conflict_strategy,
        );
    }
    fields
}

fn container_profile_diff_entries(value: &ContainerProfile) -> [(&'static str, Option<String>); 8] {
    [
        (
            "plugin.cloud_sync.diff_fields.name",
            Some(value.name.clone()),
        ),
        ("plugin.cloud_sync.diff_fields.group", value.group.clone()),
        (
            "plugin.cloud_sync.diff_fields.engine",
            Some(container_engine_label(&value.engine)),
        ),
        (
            "plugin.cloud_sync.diff_fields.container_name",
            Some(value.container_name.clone()),
        ),
        (
            "modals.new_connection.container_column_namespace",
            value.namespace.clone(),
        ),
        (
            "modals.new_connection.container_pod_container",
            value.pod_container.clone(),
        ),
        (
            "plugin.cloud_sync.diff_fields.launch_mode",
            Some(container_launch_label(&value.launch)),
        ),
        ("ssh.form.notes", value.notes.clone()),
    ]
}

pub(super) fn container_profile_summary_fields(
    value: &ContainerProfile,
) -> Vec<CloudSyncFieldDiffField> {
    let mut fields = vec![
        field(
            "plugin.cloud_sync.diff_fields.container_name",
            None,
            Some(value.container_name.clone()),
        ),
        field(
            "plugin.cloud_sync.diff_fields.engine",
            None,
            Some(container_engine_label(&value.engine)),
        ),
        field(
            "plugin.cloud_sync.diff_fields.launch_mode",
            None,
            Some(container_launch_label(&value.launch)),
        ),
    ];
    if let Some(namespace) = &value.namespace {
        fields.push(field(
            "modals.new_connection.container_column_namespace",
            None,
            Some(namespace.clone()),
        ));
    }
    if let Some(pod_container) = &value.pod_container {
        fields.push(field(
            "modals.new_connection.container_pod_container",
            None,
            Some(pod_container.clone()),
        ));
    }
    if let Some(notes) = &value.notes {
        fields.push(field("ssh.form.notes", None, Some(notes.clone())));
    }
    fields
}

pub(super) fn container_profile_changed_fields(
    before: &ContainerProfile,
    after: &ContainerProfile,
) -> Vec<CloudSyncFieldDiffField> {
    profile_entries_changed(
        container_profile_diff_entries(before),
        container_profile_diff_entries(after),
    )
}

pub(super) fn container_profile_merge_fields(
    base: &ContainerProfile,
    local: &ContainerProfile,
    remote: &ContainerProfile,
    effective: &ContainerProfile,
    conflict_strategy: &ConflictStrategy,
) -> Vec<CloudSyncFieldDiffField> {
    profile_entries_merged(
        container_profile_diff_entries(base),
        container_profile_diff_entries(local),
        container_profile_diff_entries(remote),
        container_profile_diff_entries(effective),
        conflict_strategy,
    )
}

fn remote_desktop_upstream_proxy_label(policy: &SavedUpstreamProxyPolicy) -> String {
    match policy {
        SavedUpstreamProxyPolicy::Direct => "direct".to_string(),
        SavedUpstreamProxyPolicy::UseGlobal => "global".to_string(),
        SavedUpstreamProxyPolicy::Custom { proxy } => {
            format!("{:?}://{}:{}", proxy.protocol, proxy.host, proxy.port)
        }
    }
}

fn redact_proxy_url_credentials(proxy: &str) -> String {
    let Ok(mut parsed) = url::Url::parse(proxy) else {
        return proxy.to_string();
    };
    if parsed.password().is_some() || !parsed.username().is_empty() {
        let _ = parsed.set_username(CLOUD_SYNC_FIELD_REDACTED_VALUE);
        let _ = parsed.set_password(Some(CLOUD_SYNC_FIELD_REDACTED_VALUE));
    }
    parsed.to_string()
}

fn remote_desktop_session_options_text(value: &RemoteDesktopProfile) -> Option<String> {
    let mut json = serde_json::to_value(&value.session_options).ok()?;
    if let Some(spice) = json
        .get_mut("spice")
        .and_then(serde_json::Value::as_object_mut)
    {
        if let Some(pem) = spice
            .get("caCertPem")
            .and_then(serde_json::Value::as_str)
            .filter(|pem| !pem.is_empty())
        {
            let summary = format!("<pem:{}B>", pem.len());
            spice.insert("caCertPem".into(), serde_json::Value::String(summary));
        }
        if let Some(proxy) = spice
            .get("proxy")
            .and_then(serde_json::Value::as_str)
            .filter(|proxy| !proxy.is_empty())
        {
            let redacted = redact_proxy_url_credentials(proxy);
            spice.insert("proxy".into(), serde_json::Value::String(redacted));
        }
    }
    Some(json.to_string())
}

fn remote_desktop_profile_diff_entries(
    value: &RemoteDesktopProfile,
) -> [(&'static str, Option<String>); 13] {
    [
        (
            "plugin.cloud_sync.diff_fields.name",
            Some(value.name.clone()),
        ),
        ("plugin.cloud_sync.diff_fields.group", value.group.clone()),
        ("ssh.form.notes", value.notes.clone()),
        (
            "settings_view.network.protocol",
            Some(value.protocol.provider_id().to_string()),
        ),
        (
            "plugin.cloud_sync.diff_fields.host",
            Some(value.host.clone()),
        ),
        (
            "plugin.cloud_sync.diff_fields.port",
            Some(value.port.to_string()),
        ),
        (
            "plugin.cloud_sync.diff_fields.username",
            value.username.clone(),
        ),
        ("modals.new_connection.rdp_domain", value.domain.clone()),
        (
            "modals.new_connection.remote_desktop_ssh_gateway",
            value.ssh_gateway_connection_id.clone(),
        ),
        (
            "settings_view.network.proxy",
            Some(remote_desktop_upstream_proxy_label(&value.upstream_proxy)),
        ),
        (
            "ssh.form.use_empty_password",
            Some(value.empty_password.to_string()),
        ),
        (
            "sidebar.host_filesystems.filters.read_only",
            Some(value.read_only.to_string()),
        ),
        (
            "plugin.cloud_sync.diff_fields.plugin_configuration",
            remote_desktop_session_options_text(value),
        ),
    ]
}

pub(super) fn remote_desktop_profile_summary_fields(
    value: &RemoteDesktopProfile,
) -> Vec<CloudSyncFieldDiffField> {
    let mut fields = vec![
        field(
            "settings_view.network.protocol",
            None,
            Some(value.protocol.provider_id().to_string()),
        ),
        field(
            "plugin.cloud_sync.diff_fields.host",
            None,
            Some(value.host.clone()),
        ),
        field(
            "plugin.cloud_sync.diff_fields.port",
            None,
            Some(value.port.to_string()),
        ),
    ];
    if let Some(username) = &value.username {
        fields.push(field(
            "plugin.cloud_sync.diff_fields.username",
            None,
            Some(username.clone()),
        ));
    }
    fields
}

pub(super) fn remote_desktop_profile_changed_fields(
    before: &RemoteDesktopProfile,
    after: &RemoteDesktopProfile,
) -> Vec<CloudSyncFieldDiffField> {
    profile_entries_changed(
        remote_desktop_profile_diff_entries(before),
        remote_desktop_profile_diff_entries(after),
    )
}

pub(super) fn remote_desktop_profile_merge_fields(
    base: &RemoteDesktopProfile,
    local: &RemoteDesktopProfile,
    remote: &RemoteDesktopProfile,
    effective: &RemoteDesktopProfile,
    conflict_strategy: &ConflictStrategy,
) -> Vec<CloudSyncFieldDiffField> {
    profile_entries_merged(
        remote_desktop_profile_diff_entries(base),
        remote_desktop_profile_diff_entries(local),
        remote_desktop_profile_diff_entries(remote),
        remote_desktop_profile_diff_entries(effective),
        conflict_strategy,
    )
}
