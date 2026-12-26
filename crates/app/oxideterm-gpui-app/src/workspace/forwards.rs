use gpui::{AnyElement, App, Context, KeyDownEvent, Window};
use oxideterm_forwarding::{ForwardEvent, ForwardRule, ForwardStatus};
use oxideterm_gpui_forwards::{
    FORWARDS_PORT_SCAN_INTERVAL, ForwardsPageState, ForwardsViewBindings, ForwardsViews,
};
use oxideterm_gpui_terminal::{TerminalNotice, TerminalNoticeVariant};
use oxideterm_ssh::{ConnectionState, NodeId, NodeReadiness};
use oxideterm_workspace::{Tab, TabId, TabKind, TabTitleSource};

use super::{ActiveSurface, WorkspaceApp};

mod actions;

mod mount;
mod pages;
pub(in crate::workspace) use oxideterm_forwarding::service::{
    ForwardStopRequest, ForwardingRuntimeService, ReconnectForwardRestoreRequest,
    reconnect::{cleanup_reconnect_created_forwards, reconnect_forward_rule_from_rule},
};
pub(in crate::workspace) use oxideterm_gpui_forwards::entity::{
    ForwardingDeliveryIntent, ForwardingPageScope, ForwardingWorkspaceEntity,
    ForwardingWorkspaceEvent,
};
pub(in crate::workspace) use oxideterm_gpui_forwards::{ForwardInput, ForwardingRuntimeOperation};
mod shutdown;
use shutdown::{
    WORKSPACE_SESSION_SERVICE_SHUTDOWN_GRACE_PERIOD, shutdown_workspace_session_services_blocking,
};

impl WorkspaceApp {
    pub(super) fn drain_session_services(&self) -> tokio::task::JoinHandle<()> {
        let runtime = &self.forwarding_runtime;
        let grace = WORKSPACE_SESSION_SERVICE_SHUTDOWN_GRACE_PERIOD;
        let deadline = std::time::Instant::now() + grace;
        let mosh = self.mosh_plugin_sessions.clone();
        let et = self.et_plugin_sessions.clone();
        let mosh = runtime.spawn_blocking(move || mosh.finish_shutdown(deadline));
        let et = runtime.spawn_blocking(move || et.finish_shutdown(deadline));
        let workers = runtime.spawn_blocking(move || {
            #[cfg(unix)]
            oxideterm_terminal::finish_local_pty_closes();
            oxideterm_workspace::shutdown::remaining_at(deadline)
        });
        let edits = self.sftp_external_edits.clone();
        let manager = self.sftp_transfer_manager.clone();
        let registry = self.forwarding_service.registry().clone();
        runtime.spawn(async move {
            let (workers, mosh, et, edits, _) = tokio::join!(
                workers,
                mosh,
                et,
                tokio::time::timeout(grace, edits.stop_all()),
                shutdown::shutdown_workspace_session_services(&manager, &registry, grace)
            );
            if !matches!(workers, Ok(0))
                || !matches!(mosh, Ok(true))
                || !matches!(et, Ok(true))
                || edits.is_err()
            {
                tracing::warn!(
                    remaining_workers = ?workers.ok(), mosh_drained = ?mosh.ok(),
                    et_drained = ?et.ok(), external_edits_drained = edits.is_ok(),
                    "Session cleanup incomplete"
                );
            }
        })
    }

    pub(in crate::workspace) fn shutdown_final_session_services(&self) {
        if self.session_retention.shutting_down {
            return;
        }
        self.forwarding_runtime.block_on(async {
            let _ = tokio::time::timeout(
                WORKSPACE_SESSION_SERVICE_SHUTDOWN_GRACE_PERIOD,
                self.sftp_external_edits.stop_all(),
            )
            .await;
        });
        #[cfg(unix)]
        oxideterm_terminal::finish_local_pty_closes();
        let _ = shutdown_workspace_session_services_blocking(
            self.forwarding_runtime.as_ref(),
            self.sftp_transfer_manager.as_ref(),
            self.forwarding_service.registry(),
            WORKSPACE_SESSION_SERVICE_SHUTDOWN_GRACE_PERIOD,
        );
    }
}
