use crate::workspace::WorkspaceApp;
use gpui::{Context, Window};
use oxideterm_gpui_connections::SshConnectionIntent;
use oxideterm_gpui_connections::prompts::HostKeyApproval;

impl WorkspaceApp {
    pub(in crate::workspace) fn accept_host_key_challenge(
        &mut self,
        persist: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (result, failed_intent) = self.connections.flow.update(cx, |flow, cx| {
            let intent = flow.host_key_challenge_intent();
            let approval = flow.accept_host_key(persist, &self.i18n, cx);
            let failed_intent = match (&approval, intent) {
                (
                    None | Some(HostKeyApproval::Report(_)),
                    Some(intent @ SshConnectionIntent::Et(_)),
                ) => Some(intent),
                _ => None,
            };
            (approval, failed_intent)
        });
        if let Some(intent) = failed_intent {
            let message = match &result {
                Some(HostKeyApproval::Report(message)) => message.clone(),
                _ => self.i18n.t("sftp.standalone.route_host_key_unavailable"),
            };
            self.fail_standalone_terminal_open(&intent, message);
            cx.notify();
        }
        match result {
            None => {}
            Some(HostKeyApproval::Tree {
                fingerprint,
                replacement,
                status,
            }) => {
                if let Some(message) = status {
                    self.set_connection_status(Some(message), cx);
                }
                self.accept_active_proxy_connect_host_key(
                    persist,
                    fingerprint,
                    replacement,
                    window,
                    cx,
                );
            }
            Some(HostKeyApproval::Retry {
                config,
                title,
                intent,
            }) => {
                if matches!(intent, SshConnectionIntent::Et(_)) {
                    // The flow pins the target and jumphost separately. Keep those pins
                    // with this preflight, not with future standalone reconnects.
                    self.dispatch_ssh_preflight(config, title, intent, cx);
                } else {
                    self.start_ssh_preflight(config, title, intent, cx);
                }
            }
            Some(HostKeyApproval::Continue {
                config,
                title,
                intent,
            }) => {
                // The trust dialog retired the visible card. Restore its saved
                // identity before the transport starts reporting a physical node.
                if let (Some(target), Some(attempt)) = (
                    intent.saved_preflight_target(),
                    intent.preflight_attempt_id(),
                ) {
                    let event = oxideterm_gpui_connections::preflight::terminal_preflight_event(
                        target,
                        attempt.to_owned(),
                        title.clone(),
                        format!("{}@{}:{}", config.username, config.host, config.port),
                        self.i18n.t("connections.trace.stage.preparing"),
                    );
                    self.apply_workspace_runtime_connection_trace_event(event, cx);
                }
                self.continue_verified_ssh_flow(config, title, intent, window, cx);
            }
            Some(HostKeyApproval::Report(message)) => self.set_connection_status(Some(message), cx),
        }
    }

    pub(in crate::workspace) fn cancel_host_key_challenge(&mut self, cx: &mut Context<Self>) {
        if let Some(op) = self
            .connections
            .flow
            .read(cx)
            .host_key_discovery_instance()
            .and_then(|id| self.public_mcp.discovery_open_for_instance(id))
        {
            op.cancel();
        }
        let delay = oxideterm_gpui_ui::motion::duration(
            &self.tokens,
            oxideterm_gpui_ui::motion::MotionDuration::Overlay,
        );
        let (intent, inline) = self
            .connections
            .flow
            .update(cx, |flow, cx| flow.start_host_key_cancellation(delay, cx));
        if let Some(intent) = intent {
            self.fail_standalone_terminal_open(&intent, "The host-key confirmation was cancelled");
        }
        if let Some(inline) = inline {
            self.cancel_active_proxy_connect_run(cx);
            if !inline {
                self.set_connection_status(None, cx);
            }
            cx.notify();
        }
    }
}
