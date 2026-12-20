// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::LiveSessions;
use gpui::App;
use oxideterm_gpui_remote_desktop::RemoteDesktopPublicClipboardSnapshot;
use oxideterm_public_mcp::{
    DesktopClipboardPayload, DesktopRef, DomainRequest, PublicToolCall, ToolEnvelope,
};
use oxideterm_public_mcp_host::{
    PublicMcpClipboardSnapshot, PublicMcpDesktopFrame, PublicMcpDesktopRecord, finish_serialized,
};
use oxideterm_remote_desktop::RemoteDesktopSize;
use serde_json::json;
impl LiveSessions<'_> {
    pub fn handle_public_mcp_desktop_state(&self, request: DomainRequest, cx: &mut App) {
        let PublicToolCall::DesktopState(args) = &request.call else {
            return;
        };
        match self.public_mcp_desktop_projection(&request.client_ref, &args.desktop_ref, cx) {
            Ok(desktop) => finish_serialized(request, json!({ "desktop": desktop })),
            Err(error) => request.finish(ToolEnvelope::failed(error)),
        }
    }

    pub fn handle_public_mcp_desktop_frame(&self, request: DomainRequest, cx: &mut App) {
        let desktop_ref = match &request.call {
            PublicToolCall::DesktopFrame(args) => &args.desktop_ref,
            PublicToolCall::DesktopAct(args) => &args.desktop_ref,
            _ => return,
        };
        let Ok((record, session)) =
            self.public_mcp_desktop_session(&request.client_ref, desktop_ref, cx)
        else {
            request.finish(ToolEnvelope::failed(
                "The remote desktop handle is unavailable",
            ));
            return;
        };
        let task = if let PublicToolCall::DesktopAct(args) = &request.call {
            let token = request.cancellation_token();
            match session.update(cx, |s, cx| {
                s.run_public_mcp_gesture(
                    args.graphics_epoch,
                    args.action.clone(),
                    move || token.is_cancelled(),
                    cx,
                )
            }) {
                Ok(task) => task,
                Err(error) => {
                    request.finish(ToolEnvelope::failed(error));
                    return;
                }
            }
        } else {
            gpui::Task::ready(
                session
                    .read(cx)
                    .public_mcp_frame_snapshot()
                    .ok_or_else(|| "The remote desktop has not produced a framebuffer".into()),
            )
        };
        let background = self.public_mcp.background().clone();
        let audit = session.read(cx).audit_context();
        cx.spawn(async move |_| {
            let frame = match task.await {
                Ok(frame) => frame,
                Err(error) => {
                    request.finish(ToolEnvelope::failed(error));
                    return;
                }
            };
            background.desktop_frame(
                request,
                record.tab_id,
                PublicMcpDesktopFrame {
                    size: frame.size,
                    generation: frame.generation,
                    graphics_epoch: frame.graphics_epoch,
                    bgra_bytes: zeroize::Zeroizing::new(frame.bgra_bytes),
                },
                audit,
            );
        })
        .detach();
    }

    pub fn handle_public_mcp_desktop_input(&self, request: DomainRequest, cx: &mut App) {
        let PublicToolCall::DesktopInput(args) = &request.call else {
            return;
        };
        let desktop_ref = args.desktop_ref.clone();
        let Ok((_, session)) =
            self.public_mcp_desktop_session(&request.client_ref, &desktop_ref, cx)
        else {
            request.finish(ToolEnvelope::failed(
                "The remote desktop handle is unavailable",
            ));
            return;
        };
        let result = session.update(cx, |session, _cx| {
            session.apply_public_mcp_input(args.graphics_epoch, &args.event)
        });
        match result {
            Ok(()) => finish_serialized(
                request,
                json!({ "desktop_ref": desktop_ref, "accepted": true }),
            ),
            Err(error) => request.finish(ToolEnvelope::failed(error)),
        }
    }

    pub fn handle_public_mcp_desktop_resize(&self, request: DomainRequest, cx: &mut App) {
        let PublicToolCall::ResizeDesktop(args) = &request.call else {
            return;
        };
        let desktop_ref = args.desktop_ref.clone();
        let size = RemoteDesktopSize {
            width: args.width,
            height: args.height,
        };
        let Ok((_, session)) =
            self.public_mcp_desktop_session(&request.client_ref, &desktop_ref, cx)
        else {
            request.finish(ToolEnvelope::failed(
                "The remote desktop handle is unavailable",
            ));
            return;
        };
        match session.update(cx, |session, _cx| session.apply_public_mcp_resize(size)) {
            Ok(()) => finish_serialized(
                request,
                json!({ "desktop_ref": desktop_ref, "resize_requested": true }),
            ),
            Err(error) => request.finish(ToolEnvelope::failed(error)),
        }
    }

    pub fn handle_public_mcp_desktop_clipboard_read(&self, request: DomainRequest, cx: &mut App) {
        let PublicToolCall::ReadDesktopClipboard(args) = &request.call else {
            return;
        };
        let desktop_ref = args.desktop_ref.clone();
        let Ok((record, session)) =
            self.public_mcp_desktop_session(&request.client_ref, &desktop_ref, cx)
        else {
            request.finish(ToolEnvelope::failed(
                "The remote desktop handle is unavailable",
            ));
            return;
        };
        let session = session.read(cx);
        let snapshot = match session.public_mcp_clipboard_snapshot(args.kind) {
            Ok(RemoteDesktopPublicClipboardSnapshot::Text(text)) => {
                PublicMcpClipboardSnapshot::Text(text)
            }
            Ok(RemoteDesktopPublicClipboardSnapshot::Image { format, bytes }) => {
                PublicMcpClipboardSnapshot::Image { format, bytes }
            }
            Err(error) => {
                request.finish(ToolEnvelope::failed(error));
                return;
            }
        };
        self.public_mcp.background().desktop_clipboard_read(
            request,
            record.tab_id,
            snapshot,
            session.audit_context(),
        );
    }

    pub fn handle_public_mcp_desktop_clipboard_write(&self, request: DomainRequest, cx: &mut App) {
        let PublicToolCall::WriteDesktopClipboard(args) = &request.call else {
            return;
        };
        let desktop_ref = args.desktop_ref.clone();
        let Ok((_, session)) =
            self.public_mcp_desktop_session(&request.client_ref, &desktop_ref, cx)
        else {
            request.finish(ToolEnvelope::failed(
                "The remote desktop handle is unavailable",
            ));
            return;
        };
        let result = match &args.payload {
            DesktopClipboardPayload::Text { text } => session.update(cx, |session, _cx| {
                session.write_public_mcp_clipboard_text(text)
            }),
            DesktopClipboardPayload::Image {
                artifact_ref,
                format,
            } => {
                match self.public_mcp.desktop_clipboard_image(
                    &request.client_ref,
                    artifact_ref,
                    *format,
                ) {
                    Ok((format, bytes)) => session.update(cx, |session, _cx| {
                        session.write_public_mcp_clipboard_image(format, &bytes)
                    }),
                    Err(error) => Err(error),
                }
            }
        };
        match result {
            Ok(()) => finish_serialized(
                request,
                json!({ "desktop_ref": desktop_ref, "accepted": true }),
            ),
            Err(error) => request.finish(ToolEnvelope::failed(error)),
        }
    }

    pub fn public_mcp_desktop_projection(
        &self,
        client_ref: &oxideterm_public_mcp::ClientRef,
        desktop_ref: &DesktopRef,
        cx: &gpui::App,
    ) -> Result<serde_json::Value, String> {
        let (record, session) = self.public_mcp_desktop_session(client_ref, desktop_ref, cx)?;
        let state = session.read(cx).public_mcp_state_projection();
        Ok(json!({
            "desktop_ref": desktop_ref,
            "title": record.title,
            "state": state,
        }))
    }

    fn public_mcp_desktop_session(
        &self,
        client_ref: &oxideterm_public_mcp::ClientRef,
        desktop_ref: &DesktopRef,
        cx: &gpui::App,
    ) -> Result<
        (
            PublicMcpDesktopRecord,
            gpui::Entity<oxideterm_gpui_remote_desktop::RemoteDesktopSessionEntity>,
        ),
        String,
    > {
        let record = self
            .public_mcp
            .desktop(client_ref, desktop_ref)
            .ok_or_else(|| "The remote desktop handle is unavailable".to_owned())?;
        let session = self
            .lookup
            .desktop(record.tab_id, cx)
            .ok_or_else(|| "The remote desktop session is no longer live".to_owned())?;
        Ok((record, session))
    }
}
