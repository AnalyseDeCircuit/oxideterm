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
    NativePluginHostApiSnapshot, native_plugin_returnable_host_api_response,
    native_plugin_ui_registration_from_args, native_plugin_ui_tab_id_arg,
};

pub(super) fn native_plugin_host_api_snapshot_from_workspace(
    workspace: &WorkspaceApp,
    cx: &mut Context<WorkspaceApp>,
) -> NativePluginHostApiSnapshot {
    let settings = workspace.settings_store.settings();
    let monitor_stats = workspace.ssh_registry.monitor_stats();
    let mut connection_infos = workspace.ssh_registry.list();
    connection_infos.sort_by(|left, right| left.connection_id.cmp(&right.connection_id));
    let connections = connection_infos
        .iter()
        .map(native_plugin_connection_snapshot)
        .collect::<Vec<_>>();
    let saved_connections = workspace
        .connection_store
        .connection_infos()
        .iter()
        .map(native_plugin_saved_connection_snapshot)
        .collect::<Vec<_>>();
    let connection_states = connection_infos
        .iter()
        .map(|info| {
            (
                info.connection_id.clone(),
                native_plugin_connection_state(&info.state),
            )
        })
        .collect::<HashMap<_, _>>();
    let node_connection_ids = workspace
        .node_router
        .node_metadata_snapshots()
        .into_iter()
        .filter_map(|node| {
            node.connection_id
                .map(|connection_id| (node.id.0, connection_id))
        })
        .collect::<HashMap<_, _>>();
    let session_tree = workspace.native_plugin_session_tree_snapshot_values();
    let session_node_states = native_plugin_session_state_map_from_nodes(&session_tree);
    let event_log_entries =
        native_plugin_event_log_entries(workspace.notification_center.event_log.entries.iter());
    let (active_terminal_target, terminal_nodes) =
        native_plugin_terminal_snapshots(workspace, &connection_states, cx);
    let notification_summary = native_plugin_notification_summary(
        &workspace.notification_center.notifications.entries,
        workspace.notification_center.notifications.unread_count,
        workspace
            .notification_center
            .notifications
            .unread_critical_count,
        workspace.notification_center.notifications.dnd_enabled,
    );
    let notifications =
        native_plugin_notifications_snapshot(&workspace.notification_center.notifications.entries);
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
    let theme_name = oxideterm_settings_model::ThemeTarget::Application
        .resolved_id(settings, workspace.system_dark);
    let theme_tokens = native_plugin_theme_tokens_snapshot(&workspace.tokens, theme_name);
    let available_themes = native_plugin_available_themes(settings, theme_name);
    let (cloud_sync_summary, cloud_sync_history) = {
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
    };
    let host_tools_snapshots =
        oxideterm_plugin_host_api::host_tools::native_plugin_host_tools_snapshot_array(
            workspace.host_tools.read(cx).profiler_registry(),
            &native_plugin_profiler_node_connection_ids(workspace),
        );

    NativePluginHostApiSnapshot {
        registry: workspace.plugin_entity.read(cx).registry_snapshot(),
        i18n: workspace.i18n.clone(),
        settings: serde_json::to_value(settings).unwrap_or_else(|_| json!({})),
        locale: settings.general.language.as_str().to_string(),
        theme_name: theme_name.to_string(),
        // Tauri's PluginAppAPI exposes the compact ssh_get_pool_stats shape,
        // not the full native monitor payload. Keep this RPC-compatible.
        pool_stats: json!({
            "activeConnections": monitor_stats.active_connections,
            "totalSessions": monitor_stats.total_terminals,
        }),
        layout: workspace.native_plugin_layout_snapshot(cx),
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
        workspace_summary: workspace.native_plugin_workspace_summary(cx),
    }
}
