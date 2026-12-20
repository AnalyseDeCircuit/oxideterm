// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::LiveSessions;
use gpui::App;
use oxideterm_public_mcp::{DomainRequest, PublicToolCall, history::HistoryRequest};

impl LiveSessions<'_> {
    pub fn handle_public_mcp_terminal_history(&self, request: DomainRequest, cx: &mut App) {
        let PublicToolCall::TerminalHistory(args) = &request.call else {
            return;
        };
        let HistoryRequest::Snapshot { terminal_ref, .. } = &args.request else {
            return;
        };
        let session = self
            .public_mcp_observed_terminal_pane(&request.client_ref, terminal_ref, cx)
            .ok()
            .map(|(record, pane)| (record.session_id, pane.read(cx).shared_session()));
        self.public_mcp
            .background()
            .terminal_history(request, session);
    }
}
