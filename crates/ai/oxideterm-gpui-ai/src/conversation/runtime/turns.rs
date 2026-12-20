// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{AiCompactionRuntime, AiTurnHost};
use crate::{
    conversation::{AiAcpChatLaunch, AiProviderSendPlan},
    state::AiPendingChatStream,
};
use gpui::{App, Context};
use oxideterm_ai::{AiChatStreamConfig, tool_loop::AiModelBackendServices};

impl<T: AiTurnHost> AiTurnRuntime for T {}

/// Prepare either backend only once the launch still belongs to the current turn.
pub trait AiTurnRuntime: AiTurnHost {
    fn resolve_ai_summary_stream_config(
        &self,
        compact: bool,
        cx: &App,
    ) -> Result<AiChatStreamConfig, String> {
        self.chat_state().read(cx).resolve_ai_summary_stream_config(
            self.chat_settings(),
            self.chat_i18n(),
            compact,
        )
    }

    fn ai_conversation_prompt<'a>(
        &'a self,
        cx: &'a App,
    ) -> crate::conversation::AiConversationPrompt<'a> {
        crate::conversation::AiConversationPrompt {
            state: self.chat_state().read(cx),
            settings: self.chat_settings(),
            settings_updated_at: self.settings_revision(),
            skills: self.chat_skills(),
        }
    }

    fn ai_diagnostic_base(&self, data: serde_json::Value) -> serde_json::Value {
        let ai = self.chat_settings();
        crate::stream::ai_stream_diagnostic(
            data,
            ai.tool_use.enabled,
            ai.active_provider_id.as_deref(),
            ai.active_model.as_deref(),
        )
    }

    fn ai_skill_catalog_prompt(&self) -> Option<String> {
        self.chat_skills()
            .prompt(self.chat_settings().skills.enabled)
    }
    fn ai_model_backend_services(&self, cx: &App) -> AiModelBackendServices {
        self.chat_state()
            .read(cx)
            .model_backend_services(self.chat_settings())
    }
    fn ai_acp_chat_launch(
        &self,
        config: &AiChatStreamConfig,
        cx: &App,
    ) -> Result<Option<AiAcpChatLaunch>, String> {
        crate::conversation::prepare_acp_chat_launch(config, self.chat_settings(), |agent| {
            self.resolve_ai_acp_plugin(agent, cx)
        })
    }

    fn ai_active_model_context_window(&self, config: &AiChatStreamConfig) -> usize {
        crate::conversation::ai_model_context_window(
            self.chat_settings(),
            config.provider_id.as_deref(),
            &config.model,
        )
    }

    fn start_ai_chat_stream_after_api_key_lookup(
        &mut self,
        conversation_id: String,
        config: AiChatStreamConfig,
        request_content: Option<String>,
        task_system_prompt: Option<String>,
        cx: &mut Context<Self>,
    ) {
        use crate::state::launch::{IntentReady, start_chat_launch};
        let host = cx.weak_entity();
        let notice = host.clone();
        let backend = host.clone();
        let context_window = self.ai_active_model_context_window(&config);
        let pending = AiPendingChatStream {
            launch_id: None,
            conversation_id,
            config,
            request_content,
            task_system_prompt,
            rag_system_prompt: None,
        };
        start_chat_launch(
            &self.chat_state(),
            pending,
            context_window,
            self.chat_i18n().clone(),
            move |cx| Some(backend.upgrade()?.read(cx).ai_model_backend_services(cx)),
            move |ready, cx| {
                let _ = host.update(cx, |app, cx| match ready {
                    IntentReady::Acp(turn) => app.start_acp_chat_thread(turn, cx),
                    IntentReady::Provider(turn) => {
                        app.start_ai_chat_stream_after_budget_preflight(turn, true, cx)
                    }
                });
            },
            move |error, cx| {
                let _ = notice.update(cx, |app, cx| app.chat_notice(error, true, cx));
            },
            cx,
        );
    }

    fn start_acp_chat_thread(&mut self, turn: AiPendingChatStream, cx: &mut Context<Self>) {
        let launch = match self
            .ai_acp_chat_launch(&turn.config, cx)
            .and_then(|launch| {
                launch.ok_or_else(|| "ACP launch configuration was not prepared.".to_string())
            }) {
            Ok(launch) => launch,
            Err(_) => {
                let agent = self
                    .chat_state()
                    .update(cx, |ai, _| ai.fail_acp_launch(&turn, self.chat_settings()));
                if agent
                    .as_ref()
                    .is_some_and(|agent| self.show_acp_plugin_requirement(agent, cx))
                {
                    return;
                }
                self.chat_notice(
                    self.chat_i18n()
                        .t("settings_view.ai.acp_agent_error_unknown"),
                    true,
                    cx,
                );
                return;
            }
        };
        let skill_catalog = self.ai_skill_catalog_prompt();
        let services = self.ai_model_backend_services(cx);
        if !self.conversations().start_acp_turn(
            turn.conversation_id,
            turn.config,
            turn.request_content,
            turn.task_system_prompt,
            launch,
            skill_catalog,
            services,
            cx,
        ) {
            self.chat_notice(
                self.chat_i18n()
                    .t("settings_view.ai.acp_agent_error_unknown"),
                true,
                cx,
            );
        }
    }

    fn start_ai_chat_stream_after_budget_preflight(
        &mut self,
        turn: AiPendingChatStream,
        allow_compaction: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(turn) = self
            .chat_state()
            .update(cx, |ai, cx| ai.prepare_provider_send(turn, cx))
        else {
            return;
        };
        self.send_prepared_provider_turn(turn, allow_compaction, cx);
    }

    fn send_prepared_provider_turn(
        &mut self,
        pending: AiPendingChatStream,
        allow_compaction: bool,
        cx: &mut Context<Self>,
    ) {
        match self
            .ai_conversation_prompt(cx)
            .plan_provider_turn(pending, allow_compaction)
        {
            Some(AiProviderSendPlan::Compact(pending)) => {
                let id = pending.conversation_id.clone();
                if let Err(Some(pending)) =
                    self.start_ai_compact_conversation_for(id, true, true, Some(pending), cx)
                {
                    self.start_ai_chat_stream_after_budget_preflight(*pending, false, cx);
                }
            }
            Some(AiProviderSendPlan::Launch(turn)) => self.conversations().launch_provider_turn(
                *turn,
                self.ai_model_backend_services(cx),
                self.agent_concurrency(),
                |data| self.ai_diagnostic_base(data),
                cx,
            ),
            None => {}
        }
    }
}
