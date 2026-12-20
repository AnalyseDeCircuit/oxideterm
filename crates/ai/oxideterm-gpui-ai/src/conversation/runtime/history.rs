// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::AiToolHost;
use gpui::Context;
use oxideterm_ai::{AiExecutedToolResult, ToolSessionId, tool_resources::AiApplicationTool};

impl<T: AiToolHost> HistoryExecution for T {}

pub(super) trait HistoryExecution: AiToolHost {
    /// Reads current or other conversation transcripts off the UI thread after
    /// waiting for any queued history writes to commit into the local store.
    fn start_ai_conversation_read_execution(
        &mut self,
        conversation_id: &str,
        tool_session_id: ToolSessionId,
        tool_call_id: String,
        tool_name: String,
        args: serde_json::Value,
        sender: tokio::sync::oneshot::Sender<AiExecutedToolResult>,
        cx: &mut Context<Self>,
    ) {
        let started = std::time::Instant::now();
        let snapshot = self.ai_orchestrator_snapshot_for_tool_session(Some(&tool_session_id), cx);
        let (store, committed, current_branch) = self.chat_state().update(cx, |ai, _| {
            ai.persist_chat_state();
            let committed = ai.committed_history();
            let store = ai
                .history_reader()
                .and_then(|reader| reader.conversation_store());
            let branch = ai
                .history
                .branches
                .get(conversation_id)
                .cloned()
                .unwrap_or_else(|| "main".to_string());
            (store, committed, branch)
        });
        let current = tool_name == "read_conversation_transcript";
        let tool = if current {
            AiApplicationTool::ReadConversationTranscript
        } else {
            AiApplicationTool::ReadOtherConversation
        };
        let Some(store) = store else {
            let result = tool.result(
                &snapshot,
                Err("Conversation history store is unavailable.".to_string()),
            );
            let _ = sender.send(snapshot.to_executed_tool_result(
                tool_call_id,
                tool_name,
                result,
                started.elapsed().as_millis(),
            ));
            return;
        };
        let current_conversation_id = conversation_id.to_string();
        let runtime = self.backend_runtime().clone();
        runtime.spawn(async move {
            let _ = committed.await;

            let query_result = tokio::task::spawn_blocking(move || {
                oxideterm_ai::tool_resources::ai_query_conversation_history(
                    &store,
                    &current_conversation_id,
                    current_branch,
                    current,
                    &args,
                )
            })
            .await
            .unwrap_or_else(|error| Err(format!("History read task failed: {error}")));
            let action_result = tool.result(&snapshot, query_result);
            let _ = sender.send(snapshot.to_executed_tool_result(
                tool_call_id,
                tool_name,
                action_result,
                started.elapsed().as_millis(),
            ));
        });
    }
}
