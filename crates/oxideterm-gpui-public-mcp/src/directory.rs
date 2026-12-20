// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{LiveSessions, PublicMcpWorkspaceBridge};
use gpui::App;
use oxideterm_public_mcp::{ClientRef, DomainRequest, PublicToolCall, TerminalRef, ToolEnvelope};
use oxideterm_public_mcp_host::{PublicMcpTerminalRecord, finish_serialized};
use oxideterm_terminal::TerminalSessionKind;
use oxideterm_workspace::TerminalSessionId;
use serde_json::json;

fn safe_name(title: &str) -> String {
    let title = title.trim();
    if title.contains("://") || title.chars().any(char::is_control) {
        return String::new();
    }
    oxideterm_audit::redact(title).chars().take(128).collect()
}

impl PublicMcpWorkspaceBridge {
    pub fn terminal_creator(&self, id: TerminalSessionId) -> Option<&(Option<ClientRef>, String)> {
        self.terminal_creators.get(&id)
    }
    pub fn record_creator(
        &mut self,
        id: TerminalSessionId,
        creator: Option<ClientRef>,
        title: &str,
    ) {
        self.terminal_creators
            .insert(id, (creator, safe_name(title)));
    }
    pub fn record_manual_split(
        &mut self,
        parent: Option<TerminalSessionId>,
        child: TerminalSessionId,
    ) {
        // Only inherit a stored display label. An unknown parent's live title may contain shell output.
        let label = parent
            .and_then(|id| self.terminal_creator(id))
            .map(|(_, name)| name.clone())
            .unwrap_or_default();
        self.terminal_creators.insert(child, (None, label));
    }
    pub fn rename_terminal(&mut self, id: TerminalSessionId, title: &str) {
        if let Some((_, label)) = self.terminal_creators.get_mut(&id) {
            *label = safe_name(title);
        }
    }
    pub fn forget_creator(&mut self, id: TerminalSessionId) {
        self.terminal_creators.remove(&id);
    }

    pub fn handle_public_mcp_terminal_release(&self, request: DomainRequest) {
        let PublicToolCall::ReleaseTerminal(args) = &request.call else {
            return;
        };
        match self.release_borrowed_terminal(&request.client_ref, &args.terminal_ref) {
            Ok(()) => finish_serialized(request, json!({"released": true})),
            Err(reason) => request.finish(ToolEnvelope::failed(reason)),
        }
    }

    pub fn release_public_mcp_borrowed_terminals(&self, client: &ClientRef) {
        for id in self.client_terminals(client) {
            let _ = self.release_borrowed_terminal(client, &id);
        }
    }

    pub fn revoke_borrowed_session_handles(&self, session: TerminalSessionId) {
        for (id, client) in self.terminals_for_session(session) {
            let _ = self.release_borrowed_terminal(&client, &id);
        }
    }
}
impl LiveSessions<'_> {
    pub fn register_public_mcp_discovery_terminal(
        &self,
        client: &ClientRef,
        id: TerminalSessionId,
        title: String,
        cx: &App,
    ) -> Result<TerminalRef, String> {
        if self
            .public_mcp
            .terminal_creators
            .get(&id)
            .and_then(|(owner, _)| owner.as_ref())
            != Some(client)
        {
            return Err("The new terminal does not belong to this open request".into());
        }
        let pane = self
            .lookup
            .pane(id, cx)
            .ok_or("The new terminal is no longer available")?;
        let transport = if pane.read(cx).session_kind() == TerminalSessionKind::LocalPty {
            "discovery_terminal"
        } else {
            "ssh"
        };
        let terminal_ref = TerminalRef::new();
        self.public_mcp.register_terminal(
            terminal_ref.clone(),
            PublicMcpTerminalRecord {
                backend_lifetime: pane.read(cx).shared_session().lock().backend_lifetime(),
                client_ref: client.clone(),
                session_id: id,
                transport,
                title,
                node_ref: None,
                borrowed_backend: None,
                discovered: true,
                input_state: None,
            },
        );
        Ok(terminal_ref)
    }
}
