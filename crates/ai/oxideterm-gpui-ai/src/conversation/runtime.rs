// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Desktop turn orchestration. The host resolves live owners; only the
//! delivery entry point may dispatch a provider tool after admission.
mod compaction;
mod context;
mod delivery;
mod execution;
mod history;
mod terminal;
mod turns;

pub use compaction::AiCompactionRuntime;
pub use context::{PaneContext, ambient_budget};
pub use delivery::{deliver_next, follow_chat};
pub use execution::WorkspaceToolRequest;
pub use turns::AiTurnRuntime;

use std::sync::Arc;

use super::{AiConversationController, acp_terminal::AcpTerminalBridge, actions::AiChatActions};
use crate::model_picker::host::AiModelPickerHost;
use gpui::{App, AppContext, Context, Entity, Subscription, Window};
use oxideterm_ai::{
    ToolSessionId,
    agent::AgentOptions,
    tool_resources::{AiActionResultLite, AiLiveToolServices, AiOrchestratorRuntimeSnapshot},
};
use oxideterm_gpui_terminal::{SharedTerminalSession, TerminalPane};
use oxideterm_ide_fs::NodeAgentIdeFileSystem;
use oxideterm_ssh::{ConnectionState, NodeId};
use oxideterm_workspace::{TabId, TerminalSessionId};

pub type NativeConversations = AiConversationController<NodeId, SharedTerminalSession>;

/// Tie revocation to the authority entity, not an individual turn or pane.
pub fn new_authority(cx: &mut App) -> Entity<oxideterm_ai::AiRuntimeAuthority<NodeId>> {
    cx.new(|cx| {
        cx.on_release(
            |authority: &mut oxideterm_ai::AiRuntimeAuthority<NodeId>, _| authority.shutdown(),
        )
        .detach();
        oxideterm_ai::AiRuntimeAuthority::new()
    })
}

/// Resolve preferences and window effects on demand, including after an async turn resumes.
pub trait AiTurnHost:
    Sized + 'static + for<'a> AiChatActions<Cx<'a> = Context<'a, Self>> + AiModelPickerHost
{
    fn conversations(&self) -> &NativeConversations;
    fn settings_revision(&self) -> u64;
    fn agent_concurrency(&self) -> usize;
    fn global_agent_options(&self) -> AgentOptions;
    fn notify_ai_agent_attention(
        &mut self,
        conversation: &str,
        message: &str,
        label: &str,
        cx: &mut Context<Self>,
    );
    fn acp_terminal_bridge(cx: &Context<Self>) -> AcpTerminalBridge<SharedTerminalSession>;
}

/// Access to live resources stays with the workspace. No cached pane, tab, or
/// saved profile is a substitute for resolving its owner at execution time.
pub trait AiToolHost: AiTurnHost {
    fn backend_runtime(&self) -> &Arc<tokio::runtime::Runtime>;
    fn ai_orchestrator_snapshot_for_tool_session(
        &self,
        session: Option<&ToolSessionId>,
        cx: &mut Context<Self>,
    ) -> AiOrchestratorRuntimeSnapshot;
    fn saved_connection_name(&self, id: &str) -> Option<&str>;
    fn saved_connection_node(&self, id: &str) -> Option<NodeId>;
    fn live_tool_services(&self) -> AiLiveToolServices;
    fn ide_owner(&self, node: &NodeId, tab: TabId, cx: &App) -> Option<NodeAgentIdeFileSystem>;
    fn sftp_allowed(&self, node: &NodeId) -> bool;
    fn ai_terminal_pane_for_session(
        &self,
        id: TerminalSessionId,
        cx: &App,
    ) -> Option<Entity<TerminalPane>>;
    fn ai_terminal_node(&self, id: TerminalSessionId, cx: &App) -> Option<NodeId>;
    fn connection_state(&self, node: &NodeId) -> Option<ConnectionState>;
    fn observe_session_changes(
        &self,
        changed: impl FnMut() + 'static,
        cx: &mut Context<Self>,
    ) -> Subscription;
    fn invoke_workspace_tool(
        &mut self,
        request: WorkspaceToolRequest<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AiActionResultLite;
}
