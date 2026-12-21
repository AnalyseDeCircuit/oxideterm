// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::collections::HashMap;

use super::WorkspaceApp;
pub(super) use oxideterm_plugin_host_api::profiler::native_plugin_profiler_snapshot_array;

pub(super) fn native_plugin_profiler_node_connection_ids(
    workspace: &WorkspaceApp,
) -> HashMap<String, String> {
    workspace
        .node_router
        .node_metadata_snapshots()
        .into_iter()
        .filter(|node| workspace.node_allows_host_tools(&node.id))
        .filter_map(|node| {
            node.connection_id
                .map(|connection_id| (node.id.0, connection_id))
        })
        .collect()
}
