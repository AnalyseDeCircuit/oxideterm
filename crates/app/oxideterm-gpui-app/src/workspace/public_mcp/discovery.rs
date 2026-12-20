use super::WorkspaceApp;
use crate::workspace::TerminalSessionId;
use gpui::{App, Context, Window};
use oxideterm_public_mcp::DomainRequest;
use oxideterm_public_mcp_host::DiscoveryTerminalOpen;
use oxideterm_terminal::SshShellReadiness;
use std::{sync::Arc, time::Duration};

/// The originating window owns its prompts and pre-delivery cleanup.
struct WindowOpen(DiscoveryTerminalOpen);
impl Drop for WindowOpen {
    fn drop(&mut self) {
        self.0.cancel();
    }
}

impl WorkspaceApp {
    pub(in crate::workspace) fn public_discovery_prompt_busy(
        &self,
        window: &Window,
        instance: Option<&str>,
        cx: &App,
    ) -> bool {
        let flow = self.connections.flow.read(cx);
        window.has_pending_prompt()
            || flow
                .keyboard_interactive_challenge()
                .is_some_and(|challenge| {
                    instance.is_none_or(|id| challenge.discovery_instance.as_deref() != Some(id))
                })
            || (flow.has_host_key_challenge()
                && instance.is_none_or(|id| flow.host_key_discovery_instance() != Some(id)))
            || self
                .connection_form_state(cx)
                .form
                .as_ref()
                .is_some_and(|form| {
                    instance.is_none_or(|id| {
                        form.discovery_origin
                            .as_ref()
                            .is_none_or(|origin| origin.instance_id != id)
                    })
                })
    }

    pub(super) fn open_public_discovery_terminal(
        &mut self,
        request: DomainRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let runtime = self.forwarding_runtime.handle();
        let Some(open) = self.public_mcp.begin_discovery_open(request, &runtime) else {
            return;
        };
        let Some(source) = self.discovery.source(&open.target.source_id) else {
            open.fail("The discovery source is unavailable");
            return;
        };
        let pending = Arc::new(());
        self.open_process_discovery(
            source,
            open.target.target_id.clone(),
            pending,
            None,
            Some(open.clone()),
            window,
            cx,
        );
        let released = open.clone();
        let owner = self.watch_discovery_prompt_window(
            window,
            open.instance(),
            move || released.cancel(),
            cx,
        );
        let guard = WindowOpen(open);
        cx.spawn(async move |workspace, cx| {
            let _owner = owner;
            let op = &guard.0;
            tokio::select! {
                _ = op.wait_finished() => {},
                _ = op.target.invalidated() => op.fail("The discovery target is no longer available"),
            }
            if op.cancel_transport.is_cancelled() {
                let _ = workspace.update(cx, |this, cx| {
                    if let Some(instance) = op.instance() {
                        this.clear_discovery_prompts(&instance, cx);
                    }
                    if let Some(session) = op.session()
                        && let Some(location) = this.tab_host.read(cx).terminal_location(session)
                        && this.terminal_pane_for_session(session, cx).is_some_and(|p| op.owns_backend(&p.read(cx).shared_session()))
                    {
                        this.remove_terminal_pane_in_tab(location.tab_id, location.pane_id, None, cx);
                    }
                });
            }
        })
        .detach();
    }

    fn watch_discovery_prompt_window(
        &self,
        window: &Window,
        mut instance: Option<String>,
        cancel: impl FnOnce() -> bool + 'static,
        cx: &Context<Self>,
    ) -> gpui::Subscription {
        let owner = window.window_handle().window_id();
        let workspace = cx.weak_entity();
        let mut cancel = Some(cancel);
        cx.on_window_closed(move |cx, closed| {
            if closed == owner
                && let Some(cancel) = cancel.take()
                && cancel()
                && let Some(instance) = instance.take()
            {
                // Fence delivery in the close callback. Entity updates can safely run after it.
                let workspace = workspace.clone();
                cx.defer(move |cx| {
                    let _ = workspace
                        .update(cx, |this, cx| this.clear_discovery_prompts(&instance, cx));
                });
            }
        })
    }

    fn clear_discovery_prompts(&mut self, instance: &str, cx: &mut Context<Self>) {
        self.connections.flow.update(cx, |flow, cx| {
            if flow
                .keyboard_interactive_challenge()
                .is_some_and(|c| c.discovery_instance.as_deref() == Some(instance))
            {
                flow.cancel_keyboard_interactive_challenge(Duration::ZERO, cx);
            }
            if flow.host_key_discovery_instance() == Some(instance) {
                flow.clear_host_key_challenge(cx);
            }
            flow.dismiss_discovery_form(instance, cx);
        });
    }

    pub(in crate::workspace) fn bind_public_discovery_terminal(
        &mut self,
        op: &DiscoveryTerminalOpen,
        session: TerminalSessionId,
        cx: &mut Context<Self>,
    ) {
        self.mark_public_mcp_terminal_created(session, &op.client, cx);
        let Some(pane) = self.terminal_pane_for_session(session, cx) else {
            op.fail("The new discovery terminal is unavailable");
            return;
        };
        let backend = pane.read(cx).shared_session();
        op.set_session(session, &backend);
        let (mut readiness, lifetime) = {
            let backend = backend.lock();
            let Some(readiness) = backend.ssh_shell_readiness() else {
                return op.fail("The discovery SSH terminal channel is unavailable");
            };
            (readiness, backend.backend_lifetime())
        };
        let (cols, rows) = op.grid;
        if pane
            .update(cx, |pane, cx| {
                pane.resize_grid(cols.into(), rows.into(), cx)
            })
            .is_err()
        {
            return op.fail("The discovery terminal could not apply its requested size");
        }
        let op = op.clone();
        cx.spawn(async move |workspace, cx| {
            let state = tokio::select! {
                _ = op.wait_finished() => return,
                _ = lifetime.cancelled() => None,
                result = readiness.wait_for(|state| *state != SshShellReadiness::Opening) => result.ok().map(|state| *state),
            };
            if state != Some(SshShellReadiness::Ready) {
                return op.fail("The discovery SSH terminal channel did not open");
            }
            let _ = workspace.update(cx, |this, cx| {
                let current = this.terminal_pane_for_session(session, cx).is_some_and(|pane| {
                    let session = pane.read(cx).shared_session();
                    op.owns_backend(&session) && session.lock().ssh_shell_started()
                });
                if current { this.finish_public_discovery_terminal(&op, session, cx); }
                else { op.fail("The terminal closed before delivery"); }
            });
        }).detach();
    }

    pub(in crate::workspace) fn finish_public_discovery_terminal(
        &mut self,
        op: &DiscoveryTerminalOpen,
        session: TerminalSessionId,
        cx: &mut Context<Self>,
    ) {
        let title = op
            .title
            .clone()
            .unwrap_or_else(|| format!("{} · {}", op.target.source_name, op.target.label));
        let state = self.public_mcp.state.clone();
        op.finish(&state, || {
            self.register_public_mcp_discovery_terminal(&op.client, session, title, cx)
                .map_err(|_| "The new discovery terminal is no longer available")
        });
    }
}

#[cfg(test)]
#[path = "discovery_tests.rs"]
mod tests;
