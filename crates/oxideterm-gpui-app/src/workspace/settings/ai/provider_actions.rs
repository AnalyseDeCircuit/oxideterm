use super::*;
use oxideterm_gpui_ai::provider_settings::ProviderSettingsHost;

impl WorkspaceApp {
    pub(in crate::workspace) fn refresh_ai_provider_models(
        &mut self,
        index: usize,
        provider: AiProviderView,
        cx: &mut Context<Self>,
    ) {
        self.refresh_models(index, provider, cx);
    }
    pub(in crate::workspace) fn handle_ai_workspace_event(
        &mut self,
        event: &ai_state::AiWorkspaceEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ai_state::AiWorkspaceEvent::AcpAgentProbeDeliveryReady => {
                let intents = self
                    .ai
                    .state
                    .update(cx, |ai, _cx| ai.take_acp_agent_probe_intents());
                self.edit_settings(
                    move |settings| {
                        for intent in intents {
                            if let Some(agent) = settings
                                .ai
                                .acp_agents
                                .iter_mut()
                                .find(|agent| agent.id == intent.agent_id)
                            {
                                agent.auth.status = intent.auth_status;
                                agent.status.state = intent.runtime_state;
                                agent.status.last_error_kind = intent.last_error_kind;
                            }
                        }
                    },
                    cx,
                );
                self.settings_views.notify_acp(cx);
            }
            ai_state::AiWorkspaceEvent::AcpModelDiscoveryDeliveryReady => {
                let intents = self
                    .ai
                    .state
                    .update(cx, |ai, _cx| ai.take_acp_model_discovery_intents());
                for intent in intents {
                    let conversation_exists = self
                        .ai
                        .state
                        .read(cx)
                        .conversation_state()
                        .conversations
                        .iter()
                        .any(|conversation| conversation.id == intent.conversation_id);
                    self.ai.state.update(cx, |ai, _cx| {
                        ai.apply_acp_model_discovery(intent, conversation_exists);
                    });
                }
                cx.notify();
            }
            ai_state::AiWorkspaceEvent::ChatStreamDeliveryReady => {
                let request = self
                    .ai
                    .state
                    .update(cx, |ai, cx| ai.take_chat_window_request(cx));
                if let Some((ticket, request)) = request {
                    self.apply_ai_chat_window_request(request, window, cx);
                    self.ai
                        .state
                        .update(cx, |ai, cx| ai.acknowledge_chat_window_request(ticket, cx));
                }
            }
            ai_state::AiWorkspaceEvent::CompactionDeliveryReady => {
                let deliveries = self
                    .ai
                    .state
                    .update(cx, |ai, _cx| ai.take_compaction_deliveries());
                self.apply_ai_compaction_deliveries(deliveries, cx);
                cx.notify();
            }
            ai_state::AiWorkspaceEvent::CompactionStateChanged => cx.notify(),
            ai_state::AiWorkspaceEvent::CredentialOperationReady => {
                self.deliver_credentials(cx);
            }
            ai_state::AiWorkspaceEvent::McpRuntimeChanged => {
                self.settings_views.ai_mcp.update(cx, |_, cx| cx.notify());
            }
            ai_state::AiWorkspaceEvent::ModelRefreshDeliveryReady => {
                self.deliver_model_refreshes(cx);
            }
            ai_state::AiWorkspaceEvent::ProviderKeyStatusChanged => {
                self.settings_views
                    .ai_providers
                    .update(cx, |_, cx| cx.notify());
                self.settings_views.surface.update(cx, |_, cx| cx.notify());
                App::notify(cx, self.ai.transcript.entity_id());
            }
            ai_state::AiWorkspaceEvent::SelectorProviderStatusChanged => cx.notify(),
        }
    }

    pub(in crate::workspace) fn push_ai_settings_toast(
        &mut self,
        title: String,
        variant: TerminalNoticeVariant,
        cx: &App,
    ) {
        self.push_workspace_notice(
            TerminalNotice {
                title,
                description: None,
                status_text: None,
                progress: None,
                variant,
            },
            cx,
        );
    }
}
