// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::LiveSessions;
use gpui::App;
use oxideterm_public_mcp::{ClientRef, DomainRequest, TerminalRef};
use oxideterm_public_mcp_host::{RecordingPaneAction, RecordingPaneSnapshot};
use zeroize::Zeroizing;

impl LiveSessions<'_> {
    pub fn handle_public_mcp_recording(&self, request: DomainRequest, cx: &mut App) {
        let client = request.client_ref.clone();
        self.public_mcp.recording_request(
            request,
            self.forwarding_runtime.handle(),
            |terminal, action| self.public_mcp_recording_pane(&client, terminal, action, cx),
        );
    }

    fn public_mcp_recording_pane(
        &self,
        client: &ClientRef,
        terminal: &TerminalRef,
        action: RecordingPaneAction,
        cx: &mut App,
    ) -> Result<RecordingPaneSnapshot, String> {
        let (_, pane) = self.public_mcp_terminal_pane(client, terminal, cx)?;
        let before = pane.read(cx).recording_status();
        action.validate(before.state)?;
        let size = pane.read(cx).ai_screen_snapshot();
        let stopping = matches!(action, RecordingPaneAction::Stop);
        let stopped_content = match action {
            RecordingPaneAction::Status => None,
            RecordingPaneAction::Start(title) => {
                if !pane.update(cx, |pane, cx| pane.start_recording(title, cx)) {
                    return Err("Terminal recording control unavailable".to_owned());
                }
                None
            }
            RecordingPaneAction::Pause => {
                if !pane.update(cx, |pane, cx| pane.pause_recording(cx)) {
                    return Err("Terminal recording control unavailable".to_owned());
                }
                None
            }
            RecordingPaneAction::Resume => {
                if !pane.update(cx, |pane, cx| pane.resume_recording(cx)) {
                    return Err("Terminal recording control unavailable".to_owned());
                }
                None
            }
            RecordingPaneAction::Stop => pane
                .update(cx, |pane, cx| pane.stop_recording(cx))
                .map(Zeroizing::new),
        };
        let status = if stopping {
            before
        } else {
            pane.read(cx).recording_status()
        };
        Ok(RecordingPaneSnapshot {
            status,
            size: (size.cols, size.rows),
            stopped_content,
        })
    }

    pub fn stop_public_mcp_recordings(
        &self,
        client: &ClientRef,
        terminal: Option<&TerminalRef>,
        forget: bool,
        cx: &mut App,
    ) {
        self.public_mcp.stop_recordings(
            client,
            terminal,
            forget,
            self.forwarding_runtime.handle(),
            |terminal, action| self.public_mcp_recording_pane(client, terminal, action, cx),
        );
    }
}
