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
    pub(in crate::workspace) fn shutdown_final_session_services(&self) {
        // This runs only from WorkspaceApp Entity release, after all window leases are gone.
        self.sftp_external_edits.stop_all();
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
