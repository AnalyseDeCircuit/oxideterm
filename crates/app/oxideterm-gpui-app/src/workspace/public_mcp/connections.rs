use crate::workspace::WorkspaceApp;
use crate::workspace::terminal_command_bar::{
    SavedConsoleProfileKind, delete_saved_console_profile,
};
use gpui::Context;
use oxideterm_public_mcp::DomainRequest;
use oxideterm_public_mcp_host::{ConsoleProfile, StoreEffect, public_store_error};
use std::ops::ControlFlow;
impl WorkspaceApp {
    pub(super) fn handle_public_mcp_connection_directory(&mut self, request: DomainRequest) {
        let background = self.public_mcp.background().clone();
        self.public_mcp.read_connection_directory(
            &background,
            &self.connection_store,
            &self.discovery,
            request,
        );
    }

    pub(super) fn dispatch_public_store_request(
        &mut self,
        request: DomainRequest,
        cx: &mut Context<Self>,
    ) -> Option<DomainRequest> {
        let effect = self.public_mcp.dispatch_store_request(
            request,
            &mut self.connection_store,
            |store, kind, id| {
                let kind = match kind {
                    ConsoleProfile::Telnet => SavedConsoleProfileKind::Telnet,
                    ConsoleProfile::Serial => SavedConsoleProfileKind::Serial,
                    ConsoleProfile::Mosh => SavedConsoleProfileKind::Mosh,
                    ConsoleProfile::Et => SavedConsoleProfileKind::Et,
                };
                delete_saved_console_profile(store, &self.terminal_history_store, kind, id)
                    .map_err(public_store_error)
            },
        );
        match effect {
            ControlFlow::Continue(request) => return Some(request),
            ControlFlow::Break(StoreEffect::Unchanged) => return None,
            ControlFlow::Break(StoreEffect::RefreshSsh) => self.sync_saved_ssh_tools(cx),
            ControlFlow::Break(StoreEffect::Changed) => {}
        }
        self.queue_cloud_sync_dirty_refresh(cx);
        cx.notify();
        None
    }
}
