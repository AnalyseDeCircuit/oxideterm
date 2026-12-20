// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{AiTurnHost, AiTurnRuntime};
use crate::state::AiPendingChatStream;
use crate::state::compaction::{
    AiCompactionBindings, AiCompactionEffect, AiCompactionProfile, AiCompactionRequest,
};
use gpui::{App, Context};
use std::rc::Rc;

impl<T: AiTurnHost> AiCompactionRuntime for T {}

pub trait AiCompactionRuntime: AiTurnHost {
    fn compact_active_conversation(&mut self, focus: Option<String>, cx: &mut Context<Self>) {
        if let Some(request) = self
            .chat_state()
            .read(cx)
            .active_compaction_request_with_focus(false, focus)
        {
            let _ = self.request_ai_compaction(request, cx);
        }
    }

    fn maybe_start_ai_auto_compaction(&mut self, conversation_id: &str, cx: &mut Context<Self>) {
        if let Some(request) = self
            .chat_state()
            .read(cx)
            .auto_compaction_request(conversation_id)
        {
            let _ = self.request_ai_compaction(request, cx);
        }
    }

    fn start_ai_compact_conversation_for(
        &mut self,
        conversation_id: String,
        silent: bool,
        force: bool,
        resume_after: Option<AiPendingChatStream>,
        cx: &mut Context<Self>,
    ) -> Result<(), Option<Box<AiPendingChatStream>>> {
        self.request_ai_compaction(
            AiCompactionRequest::compact(conversation_id, silent, force, resume_after),
            cx,
        )
    }

    fn start_ai_summarize_conversation(&mut self, cx: &mut Context<Self>) {
        if let Some(request) = self.chat_state().read(cx).active_compaction_request(true) {
            let _ = self.request_ai_compaction(request, cx);
        }
    }

    fn read_ai_compaction_profile(
        &self,
        compact: bool,
        cx: &App,
    ) -> Result<AiCompactionProfile, String> {
        let config = self.resolve_ai_summary_stream_config(compact, cx)?;
        let context_window = self.ai_active_model_context_window(&config);
        Ok(AiCompactionProfile {
            config,
            context_window,
        })
    }

    fn request_ai_compaction(
        &mut self,
        request: AiCompactionRequest,
        cx: &mut Context<Self>,
    ) -> Result<(), Option<Box<AiPendingChatStream>>> {
        let profile = self.read_ai_compaction_profile(!request.summarize, cx);
        let owner = cx.weak_entity();
        let effects = owner.clone();
        let meter = owner.clone();
        let bindings = AiCompactionBindings {
            should_compact: Rc::new(move |conversation, cx| {
                meter.upgrade().is_some_and(|entity| {
                    let app = entity.read(cx);
                    app.resolve_ai_stream_config(cx).is_ok_and(|config| {
                        app.ai_conversation_prompt(cx)
                            .should_auto_compact_history(conversation, config)
                    })
                })
            }),
            i18n: self.chat_i18n().clone(),
            current_profile: Rc::new(move |compact, cx| {
                Some(
                    owner
                        .upgrade()?
                        .read(cx)
                        .read_ai_compaction_profile(compact, cx),
                )
            }),
            dispatch: Rc::new(move |effect, cx| {
                let _ = effects.update(cx, |app, cx| app.handle_ai_compaction_effect(effect, cx));
            }),
        };
        self.chat_state().update(cx, |state, cx| {
            state.start_compaction_request(request, profile, bindings, cx)
        })
    }

    fn handle_ai_compaction_effect(&mut self, effect: AiCompactionEffect, cx: &mut Context<Self>) {
        match effect {
            AiCompactionEffect::ShowError(message) => self.chat_notice(message, true, cx),
            AiCompactionEffect::ShowNotice(message) => self.chat_notice(message, false, cx),
            AiCompactionEffect::Resume(pending) => {
                if self
                    .chat_state()
                    .read(cx)
                    .can_resume_compacted_turn(&pending)
                {
                    self.start_ai_chat_stream_after_budget_preflight(pending, false, cx);
                }
            }
        }
    }

    fn drain_compaction(&mut self, cx: &mut Context<Self>) {
        let deliveries = self
            .chat_state()
            .update(cx, |ai, _| ai.take_compaction_deliveries());
        for delivery in deliveries {
            let effects = self.chat_state().update(cx, |state, cx| {
                state.apply_compaction_delivery(
                    delivery,
                    self.chat_i18n(),
                    |data| self.ai_diagnostic_base(data),
                    cx,
                )
            });
            for effect in effects {
                self.handle_ai_compaction_effect(effect, cx);
            }
        }
    }
}
