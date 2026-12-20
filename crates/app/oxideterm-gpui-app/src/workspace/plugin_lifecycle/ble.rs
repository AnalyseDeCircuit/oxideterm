// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::WorkspaceApp;
use gpui::{Context, Task};
use oxideterm_plugin_host_api::{
    ble::BleNotificationRouteRegistration, bridge::notifications::BleNotificationRouter,
};
use oxideterm_plugin_registry::NATIVE_PLUGIN_BLE_NOTIFICATION_EVENT;

/// Spawns the dispatcher task that owns route registration and plugin
/// deactivation cleanup. Each accepted route gets a pump task; pumps end on
/// cancellation, session-worker drop, or workspace teardown — whichever comes
/// first — and always run their own CCCD unsubscribe.
pub(in crate::workspace) fn spawn_ble_notification_dispatcher(
    router: BleNotificationRouter,
    mut registrations: tokio::sync::mpsc::UnboundedReceiver<BleNotificationRouteRegistration>,
    deactivations: tokio::sync::mpsc::UnboundedReceiver<String>,
    cx: &mut Context<WorkspaceApp>,
) -> Task<()> {
    cx.spawn(async move |workspace, cx| {
        let mut deactivations = deactivations;
        // The entity drops its sender only at teardown; once closed there is
        // nothing left to revoke, so the branch is disabled for good.
        let mut deactivations_open = true;
        loop {
            tokio::select! {
                maybe_registration = registrations.recv() => {
                    let Some(registration) = maybe_registration else {
                        break;
                    };
                    let pump = router.pump(registration);
                    // Pumps dispatch events through the workspace, so they are
                    // spawned from inside an entity update. A failed update
                    // means the workspace is gone and the loop ends.
                    if workspace
                        .update(cx, |_, cx| {
                            cx.spawn(async move |workspace, cx| {
                                pump.run(|plugin_id, event_payload| {
                                    workspace.update(cx, |workspace, cx| {
                                        workspace.dispatch_native_plugin_event(
                                            plugin_id,
                                            NATIVE_PLUGIN_BLE_NOTIFICATION_EVENT,
                                            event_payload,
                                            cx,
                                        );
                                    }).is_ok()
                                }).await;
                            })
                            .detach();
                        })
                        .is_err()
                    {
                        break;
                    }
                }
                maybe_plugin = deactivations.recv(), if deactivations_open => {
                    match maybe_plugin {
                        Some(plugin_id) => router.cancel_all_for_plugin(&plugin_id),
                        None => deactivations_open = false,
                    }
                }
            }
        }
    })
}
