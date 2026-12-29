// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Workspace sampling for read-only native plugin host API snapshots.
//!
//! `oxideterm-plugin-host-api` owns the DTO and dispatcher. The GPUI app only
//! reads live workspace state that requires `WorkspaceApp` or `Context`.

use gpui::Context;
use oxideterm_cloud_sync::plugin_snapshot::{
    native_plugin_cloud_sync_history, native_plugin_cloud_sync_summary,
};
use oxideterm_plugin_host_api::bridge::snapshots::workspace::*;
use serde_json::json;
use std::collections::HashMap;

use super::*;

pub(super) use oxideterm_plugin_host_api::readonly::{
    NativePluginHostApiSnapshot, native_plugin_ui_registration_from_args,
    native_plugin_ui_tab_id_arg,
};

pub(super) fn native_plugin_host_api_snapshot_from_workspace(
    workspace: &WorkspaceApp,
    nodes: Vec<oxideterm_ssh::NodeMetadataSnapshot>,
    profiler_node_connection_ids: &HashMap<String, String>,
    request: &oxideterm_plugin_host_api::bridge::dispatch::ViewRequest,
    cx: &mut Context<WorkspaceApp>,
) -> NativePluginHostApiSnapshot {
    let settings = workspace.settings_store.settings();
    let ns = request.namespace.as_str();
    let method = request.method.as_str();
    let summary = matches!(
        (ns, method),
        ("app", "getWorkspaceSummary") | ("ui", "openWorkspace")
    );
    let pool_stats = if ns == "api" || (ns == "app" && method == "getPoolStats") {
        let stats = workspace.ssh_registry.monitor_stats();
        json!({"activeConnections": stats.active_connections, "totalSessions": stats.total_terminals})
    } else {
        Value::Null
    };
    let mut connection_infos = if matches!(ns, "connections" | "api" | "terminal") {
        workspace.ssh_registry.list()
    } else {
        Vec::new()
    };
    connection_infos.sort_by(|left, right| left.connection_id.cmp(&right.connection_id));
    let connections = connection_infos
        .iter()
        .map(native_plugin_connection_snapshot)
        .collect::<Vec<_>>();
    let saved_connections = if ns == "connections" {
        workspace
            .connection_store
            .connection_infos()
            .iter()
            .map(native_plugin_saved_connection_snapshot)
            .collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    let connection_states = connection_infos
        .iter()
        .map(|info| {
            (
                info.connection_id.clone(),
                native_plugin_connection_state(&info.state),
            )
        })
        .collect::<HashMap<_, _>>();
    let node_connection_ids = nodes
        .iter()
        .filter_map(|node| {
            node.connection_id
                .as_ref()
                .map(|connection_id| (node.id.0.clone(), connection_id.clone()))
        })
        .collect::<HashMap<_, _>>();
    let session_tree = if summary || ns == "sessions" {
        workspace.native_plugin_session_tree_snapshot_values(nodes, cx)
    } else {
        Vec::new()
    };
    let workspace_summary = if summary {
        workspace.native_plugin_workspace_summary(&session_tree, cx)
    } else {
        Value::Null
    };
    let session_node_states = native_plugin_session_state_map_from_nodes(&session_tree);
    let (event_log_entries, notification_summary, notifications) =
        if matches!(ns, "eventLog" | "notifications") {
            workspace
                .plugin_entity
                .read(cx)
                .activity_cache
                .borrow_mut()
                .snapshot(&workspace.notification_center)
        } else {
            Default::default()
        };
    let (active_terminal_target, terminal_nodes) = if ns == "terminal" {
        native_plugin_terminal_snapshots(
            workspace,
            &connection_states,
            method,
            request.target.as_deref(),
            cx,
        )
    } else {
        Default::default()
    };
    let (quick_command_metadata, quick_commands) = if ns == "quickCommands" {
        let terminal = workspace.terminal.read(cx);
        let quick_command_store = &terminal.quick_commands.store;
        let quick_command_metadata = native_plugin_quick_command_metadata(
            &quick_command_store.categories,
            &quick_command_store.commands,
        );
        let quick_commands = json!({
            "categories": &quick_command_store.categories,
            "commands": &quick_command_store.commands,
        });
        (quick_command_metadata, quick_commands)
    } else {
        Default::default()
    };
    let theme_name = oxideterm_settings_model::ThemeTarget::Application
        .resolved_id(settings, workspace.system_dark);
    let theme_tokens = if ns == "theme" {
        native_plugin_theme_tokens_snapshot(&workspace.tokens, theme_name)
    } else {
        Value::Null
    };
    let available_themes = if ns == "theme" {
        native_plugin_available_themes(settings, theme_name)
    } else {
        Value::Null
    };
    let (cloud_sync_summary, cloud_sync_history) = if ns == "cloudSync" {
        let cloud_sync = workspace.cloud_sync.read(cx);
        let persisted_state = cloud_sync.controller.store.state();
        (
            native_plugin_cloud_sync_summary(
                persisted_state,
                cloud_sync.controller.active_action,
                cloud_sync.controller.progress.as_ref(),
            ),
            native_plugin_cloud_sync_history(&persisted_state.sync_history),
        )
    } else {
        Default::default()
    };
    let host_tools_snapshots = if ns == "hostTools" && method == "getSnapshot" {
        oxideterm_plugin_host_api::host_tools::native_plugin_host_tools_snapshot_array(
            workspace.host_tools.read(cx).profiler_registry(),
            &workspace.node_router,
            profiler_node_connection_ids,
        )
    } else {
        Value::Null
    };

    NativePluginHostApiSnapshot {
        registry: workspace.plugin_entity.read(cx).registry_snapshot(),
        i18n: workspace.i18n.clone(),
        settings: if matches!(
            (ns, method),
            ("app", "getSettings" | "getSettingsSummary") | ("settings", "exportSyncableSettings")
        ) {
            serde_json::to_value(settings).unwrap_or_else(|_| json!({}))
        } else {
            Value::Null
        },
        locale: settings.general.language.as_str().to_string(),
        theme_name: theme_name.to_string(),
        pool_stats,
        layout: if ns == "ui" && method == "getLayout" {
            workspace.native_plugin_layout_snapshot(cx)
        } else {
            Value::Null
        },
        connections,
        saved_connections,
        connection_states,
        node_connection_ids,
        session_tree,
        session_node_states,
        event_log_entries,
        active_terminal_target,
        terminal_nodes,
        notification_summary,
        notifications,
        quick_command_metadata,
        quick_commands,
        theme_tokens,
        available_themes,
        cloud_sync_summary,
        cloud_sync_history,
        host_tools_snapshots,
        workspace_summary,
    }
}
