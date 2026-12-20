use oxideterm_gpui_ai::conversation::{
    ai_tool_use_policy_from_settings,
    runtime::{AiCompactionRuntime, AiTurnHost, AiTurnRuntime, NativeConversations},
};

impl AiTurnHost for WorkspaceApp {
    fn conversations(&self) -> &NativeConversations {
        &self.ai.conversations
    }
    fn settings_revision(&self) -> u64 {
        self.settings_store.updated_at()
    }
    fn acp_terminal_bridge(
        cx: &Context<Self>,
    ) -> oxideterm_gpui_ai::conversation::acp_terminal::AcpTerminalBridge<SharedTerminalSession>
    {
        WorkspaceApp::acp_terminal_bridge(cx)
    }
    fn notify_ai_agent_attention(
        &mut self,
        conversation_id: &str,
        message_id: &str,
        label: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(description) = self
            .ai
            .state
            .read(cx)
            .agent_attention_description_for_visibility(
                conversation_id,
                message_id,
                self.ai_sidebar_visible(),
            )
        else {
            return;
        };
        self.push_notification_entry(
            WorkspaceNotificationKind::Agent,
            WorkspaceNotificationSeverity::Warning,
            self.i18n.t(label),
            Some(description),
            WorkspaceNotificationScope::Global,
            Some(format!(
                "agent-attention:{conversation_id}:{message_id}:{label}"
            )),
        );
    }
    fn global_agent_options(&self) -> oxideterm_ai::agent::AgentOptions {
        oxideterm_gpui_settings_view::ai::subagents::global_agent_options(
            self.settings_store.settings(),
        )
    }

    fn agent_concurrency(&self) -> usize {
        oxideterm_gpui_settings_view::ai::subagents::agent_concurrency(
            self.settings_store.settings(),
        )
    }
}
use oxideterm_ai::chat_tools::ai_active_tool_count;
impl WorkspaceApp {
    fn record_ai_memory_usage(&mut self, entry_ids: &[String], cx: &mut Context<Self>) {
        if entry_ids.is_empty() {
            return;
        }
        self.edit_settings(
            |settings| {
                oxideterm_ai::tool_resources::record_memory_usage(
                    &mut settings.ai.memory,
                    entry_ids,
                );
            },
            cx,
        );
    }

    fn resolve_ai_stream_config(&self, cx: &App) -> Result<AiChatStreamConfig, String> {
        let settings = &self.settings_store.settings().ai;
        let uses_scoped_memory = settings.memory.enabled && !settings.memory.entries.is_empty();
        let project = uses_scoped_memory
            .then(|| self.active_terminal_cwd_snapshot(cx))
            .flatten()
            .map(|snapshot| snapshot.path().to_string());
        let host = self
            .active_ssh_terminal_node_id(cx)
            .and_then(|id| self.node_router.resolve_connection_now(&id).ok())
            .map(|connection| connection.connection_id);
        let user = uses_scoped_memory.then(whoami::username);
        self.ai.state.read(cx).resolve_ai_stream_config(
            self.global_agent_options().enabled,
            settings,
            &self.i18n,
            self.ai_web_provider_id().is_ok(),
            host.clone(),
            oxideterm_gpui_ai::conversation::AiMemoryScope {
                user: user.as_deref(),
                project: project.as_deref(),
                host: host.as_deref(),
            },
        )
    }
    pub(in crate::workspace) fn ai_web_provider_id(
        &self,
    ) -> Result<String, oxideterm_ai::web::WebError> {
        let settings = self.settings_store.settings();
        oxideterm_ai::web::configured_provider_id(&settings.ai)
    }

    pub(in crate::workspace) fn resolve_ai_acp_permission(
        &mut self,
        generation: u64,
        tool_call_id: String,
        option_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.ai
            .conversations
            .resolve_acp_permission(generation, &tool_call_id, option_id, cx);
    }
    pub(in crate::workspace) fn start_ai_summarize_conversation(&mut self, cx: &mut Context<Self>) {
        AiCompactionRuntime::start_ai_summarize_conversation(self, cx);
    }
}
