// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{App, Context, Entity, PathPromptOptions, Window};
use oxideterm_gpui_terminal::{
    TerminalNotice, TerminalNoticeVariant, TerminalPane, TerminalSessionLogState,
};
use oxideterm_i18n::I18n;
use oxideterm_terminal_recording::RecordedCast;
use oxideterm_theme::ThemeTokens;
use oxideterm_workspace::PaneId;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::SystemTime,
};

pub struct PendingExport {
    label: String,
    recording: RecordedCast,
    context: Option<oxideterm_audit::AuditContext>,
}

#[derive(Default)]
struct Unsaved(std::collections::VecDeque<PendingExport>);
impl gpui::Global for Unsaved {}

pub fn pending_label(cx: &App) -> Option<&str> {
    cx.try_global::<Unsaved>()?
        .0
        .front()
        .map(|p| p.label.as_str())
}

fn terminal_recording_default_name_label(session_label: &str) -> String {
    // Tauri uses sessionId.slice(0, 8) in the suggested asciicast file name.
    session_label.chars().take(8).collect()
}

fn terminal_output_export_name_label(session_label: &str) -> String {
    let sanitized: String = session_label
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
                ch
            } else {
                '-'
            }
        })
        .take(32)
        .collect();
    let trimmed = sanitized.trim_matches('-');
    if trimmed.is_empty() {
        "session".to_string()
    } else {
        trimmed.to_string()
    }
}
pub trait SessionCaptureHost: Sized + 'static {
    fn capture_tokens(&self) -> ThemeTokens;
    fn capture_i18n(&self) -> &I18n;
    fn capture_notice(&self, notice: TerminalNotice, cx: &mut Context<Self>);
    fn capture_pane(&self, id: PaneId, cx: &App) -> Option<Entity<TerminalPane>>;
    fn remember_log_directory(&mut self, directory: &Path, cx: &mut Context<Self>);

    fn start_session_log(
        &mut self,
        pane_id: PaneId,
        ask_directory: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane) = self.capture_pane(pane_id, cx) else {
            return;
        };
        if !ask_directory {
            self.start_terminal_session_log_on_pane(&pane, None, cx);
            return;
        }
        if !pane.update(cx, |pane, _| pane.begin_session_log_selection()) {
            return;
        }
        let source_session = Arc::downgrade(&pane.read(cx).shared_session());
        let weak_pane = pane.downgrade();
        let window_handle = window.window_handle();
        let selection = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                self.capture_i18n()
                    .t("terminal.session_log.select_directory")
                    .into(),
            ),
        });
        cx.spawn(async move |workspace, cx| {
            let outcome = async {
                let directory = match selection.await {
                    Ok(Ok(Some(paths))) => paths.into_iter().next()?,
                    Ok(Ok(None)) => return None,
                    Ok(Err(_)) | Err(_) => {
                        let _ = workspace.update(cx, |this, cx| {
                            this.notify_session_log_start(false, cx);
                        });
                        return None;
                    }
                };
                let prompt = window_handle
                    .update(cx, |_, window, cx| {
                        // Another prompt may have opened while the native picker was pending.
                        if window.has_pending_prompt() {
                            return None;
                        }
                        workspace
                            .update(cx, |this, cx| {
                                let pane = weak_pane.upgrade()?;
                                let current = this.capture_pane(pane_id, cx)?;
                                let source = source_session.upgrade()?;
                                if current != pane
                                    || !Arc::ptr_eq(&source, &pane.read(cx).shared_session())
                                    || !pane.read(cx).session_log_available()
                                    || pane.read(cx).session_log_status().state
                                        != TerminalSessionLogState::Idle
                                {
                                    return None;
                                }
                                Some(oxideterm_gpui_terminal::prompt_session_log_directory(
                                    this.capture_tokens(),
                                    oxideterm_gpui_terminal::SessionLogDirectoryPrompt {
                                        title: this
                                            .capture_i18n()
                                            .t("terminal.session_log.directory_prompt_title"),
                                        directory: directory.to_string_lossy().to_string(),
                                        remember: this
                                            .capture_i18n()
                                            .t("terminal.session_log.remember_directory"),
                                        cancel: this.capture_i18n().t("common.actions.cancel"),
                                        confirm: this.capture_i18n().t("common.actions.confirm"),
                                    },
                                    window,
                                    cx,
                                ))
                            })
                            .ok()
                            .flatten()
                    })
                    .ok()
                    .flatten()?;
                let remember = prompt.await?;
                Some((directory, remember))
            }
            .await;
            let _ = workspace.update(cx, |this, cx| {
                let Some(pane) = weak_pane.upgrade() else {
                    return;
                };
                pane.update(cx, |pane, _| pane.end_session_log_selection());
                let Some((directory, remember)) = outcome else {
                    return;
                };
                let Some(current) = this.capture_pane(pane_id, cx) else {
                    return;
                };
                let Some(source) = source_session.upgrade() else {
                    return;
                };
                if current != pane
                    || !Arc::ptr_eq(&source, &pane.read(cx).shared_session())
                    || !pane.read(cx).session_log_available()
                    || pane.read(cx).session_log_status().state != TerminalSessionLogState::Idle
                {
                    return;
                }
                if !this.start_terminal_session_log_on_pane(&pane, Some(directory.clone()), cx) {
                    return;
                }
                if remember {
                    this.remember_log_directory(&directory, cx);
                }
            });
        })
        .detach();
    }

    fn start_terminal_session_log_on_pane(
        &mut self,
        pane: &gpui::Entity<TerminalPane>,
        directory: Option<PathBuf>,
        cx: &mut Context<Self>,
    ) -> bool {
        let result = pane.update(cx, |pane, cx| {
            pane.start_session_log_in_directory(directory, cx)
        });
        let started = result.is_ok();
        self.notify_session_log_start(started, cx);
        started
    }

    fn notify_session_log_start(&self, started: bool, cx: &mut Context<Self>) {
        let (title_key, variant) = if started {
            (
                "terminal.session_log.started",
                TerminalNoticeVariant::Success,
            )
        } else {
            (
                "terminal.session_log.start_failed",
                TerminalNoticeVariant::Error,
            )
        };
        self.capture_notice(
            TerminalNotice {
                title: self.capture_i18n().t(title_key),
                description: None,
                status_text: None,
                progress: None,
                variant,
            },
            cx,
        );
        cx.notify();
    }
    fn stop_session_log(&self, pane: Entity<TerminalPane>, cx: &mut Context<Self>) {
        let result = pane.update(cx, |pane, cx| pane.stop_session_log(cx));
        let (title_key, description, variant) = match result {
            Ok(Some(path)) => (
                "terminal.session_log.stopped",
                Some(path.to_string_lossy().to_string()),
                TerminalNoticeVariant::Success,
            ),
            Ok(None) => return,
            Err(_) => (
                "terminal.session_log.stop_failed",
                None,
                TerminalNoticeVariant::Error,
            ),
        };
        self.capture_notice(
            TerminalNotice {
                title: self.capture_i18n().t(title_key),
                description,
                status_text: None,
                progress: None,
                variant,
            },
            cx,
        );
        cx.notify();
    }
    fn open_session_log(
        &self,
        pane: Entity<TerminalPane>,
        open: impl FnOnce(&Path) -> Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        let status = pane.read(cx).session_log_status();
        let writer_failed = status.failed;
        let Some(path) = status.path else {
            return;
        };
        let flush_result = if writer_failed {
            Ok(())
        } else {
            pane.update(cx, |pane, _cx| pane.flush_session_log())
        };
        let result = flush_result.and_then(|()| open(&path));
        if result.is_err() {
            self.capture_notice(
                TerminalNotice {
                    title: self.capture_i18n().t("terminal.session_log.open_failed"),
                    description: None,
                    status_text: None,
                    progress: None,
                    variant: TerminalNoticeVariant::Error,
                },
                cx,
            );
        }
    }
    fn start_capture(
        &self,
        pane: Entity<TerminalPane>,
        title: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if !pane.update(cx, |pane, cx| pane.start_recording(title, cx)) {
            self.capture_failure(cx);
            return;
        }
        self.capture_notice(
            TerminalNotice {
                title: self.capture_i18n().t("terminal.recording.started"),
                description: None,
                status_text: None,
                progress: None,
                variant: TerminalNoticeVariant::Success,
            },
            cx,
        );
    }
    fn stop_capture(
        &mut self,
        pane: Entity<TerminalPane>,
        session_label: String,
        cx: &mut Context<Self>,
    ) {
        let Some(pending) = pane.update(cx, |pane, cx| pane.finish_recording(cx)) else {
            self.capture_failure(cx);
            return;
        };
        let context = pane.read(cx).audit_context();
        let stamp = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis();
        let label = format!(
            "oxideterm-{}-{stamp}.cast",
            terminal_recording_default_name_label(&session_label)
        );
        let worker = cx
            .background_executor()
            .spawn(async move { pending.wait() });
        cx.spawn(async move |weak, cx| match worker.await {
            Ok(recording) => {
                let mut export = Some(PendingExport {
                    label,
                    context,
                    recording,
                });
                let _ = weak.update(cx, |this, cx| {
                    let item = export.take().unwrap();
                    if item.recording.interrupted {
                        this.capture_failure(cx);
                    }
                    this.prompt_save_terminal_recording(item, cx);
                });
                if let Some(item) = export {
                    cx.update(|app| app.default_global::<Unsaved>().0.push_back(item));
                }
            }
            Err(_) => {
                let _ = weak.update(cx, |this, cx| this.capture_failure(cx));
            }
        })
        .detach();
        cx.notify();
    }

    fn capture_failure(&self, cx: &mut Context<Self>) {
        self.capture_notice(
            TerminalNotice {
                title: self.capture_i18n().t("terminal.recording.interrupted"),
                description: None,
                status_text: None,
                progress: None,
                variant: TerminalNoticeVariant::Error,
            },
            cx,
        );
    }

    fn resolve_pending_capture(&mut self, save: bool, cx: &mut Context<Self>) {
        if let Some(item) = cx.default_global::<Unsaved>().0.pop_front() {
            if save {
                self.prompt_save_terminal_recording(item, cx);
            }
            cx.notify();
        }
    }

    fn save_terminal_output_to_file(
        &mut self,
        pane: Entity<TerminalPane>,
        session_label: String,
        cx: &mut Context<Self>,
    ) {
        let content = pane.read(cx).buffer_text();
        let audit_context = pane.read(cx).audit_context();
        let directory = std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|home| home.join("Downloads"))
            .unwrap_or_else(|| PathBuf::from("."));
        let timestamp = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|duration| duration.as_millis())
            .unwrap_or_default();
        let label = terminal_output_export_name_label(&session_label);
        let suggested = format!("oxideterm-{label}-{timestamp}.log");
        let receiver = cx.prompt_for_new_path(&directory, Some(&suggested));
        let mut audit = oxideterm_audit::AuditOperation::in_request(
            audit_context.as_ref(),
            oxideterm_audit::AuditCategory::Automation,
            "terminal_output_export",
            Some(&format!("bytes={}", content.len())),
        );
        cx.spawn(async move |weak, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(path))) => fs::write(&path, content.as_bytes())
                    .map(|_| Some(path))
                    .map_err(|error| error.to_string()),
                Ok(Ok(None)) => Ok(None),
                Ok(Err(error)) => Err(error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            if let Ok(Some(path)) = &result {
                audit.summary(&format!("bytes={}; path={}", content.len(), path.display()));
            }
            audit.finish(
                match &result {
                    Ok(Some(_)) => oxideterm_audit::AuditOutcome::Succeeded,
                    Ok(None) => oxideterm_audit::AuditOutcome::Cancelled,
                    Err(_) => oxideterm_audit::AuditOutcome::Failed,
                },
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                result
                    .as_ref()
                    .ok()
                    .and_then(|path| path.as_ref())
                    .map(|_| content.len() as u64),
            );
            let _ = weak.update(cx, |this, cx| {
                match result {
                    Ok(Some(path)) => {
                        this.capture_notice(
                            TerminalNotice {
                                title: this.capture_i18n().t("terminal.session_log.output_saved"),
                                description: Some(path.to_string_lossy().to_string()),
                                status_text: None,
                                progress: None,
                                variant: TerminalNoticeVariant::Success,
                            },
                            cx,
                        );
                    }
                    Ok(None) => {}
                    Err(error) => {
                        this.capture_notice(
                            TerminalNotice {
                                title: this
                                    .capture_i18n()
                                    .t("terminal.session_log.output_save_failed"),
                                description: Some(error),
                                status_text: None,
                                progress: None,
                                variant: TerminalNoticeVariant::Error,
                            },
                            cx,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn prompt_save_terminal_recording(
        &mut self,
        mut export: PendingExport,
        cx: &mut Context<Self>,
    ) {
        let directory = std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|home| home.join("Downloads"))
            .unwrap_or_else(|| PathBuf::from("."));
        let receiver = cx.prompt_for_new_path(&directory, Some(&export.label));
        let bytes = export.recording.bytes;
        let mut audit = oxideterm_audit::AuditOperation::in_request(
            export.context.as_ref(),
            oxideterm_audit::AuditCategory::Automation,
            "terminal_recording_export",
            Some(&format!("bytes={bytes}")),
        );
        cx.spawn(async move |weak, cx| {
            let result = match receiver.await {
                Ok(Ok(Some(path))) => {
                    let (returned, result) = cx
                        .background_executor()
                        .spawn(async move {
                            let result = export
                                .recording
                                .save(&path)
                                .map(|_| Some(path))
                                .map_err(|e| e.to_string());
                            (export, result)
                        })
                        .await;
                    export = returned;
                    result
                }
                Ok(Ok(None)) => Ok(None),
                Ok(Err(error)) => Err(error.to_string()),
                Err(error) => Err(error.to_string()),
            };
            if let Ok(Some(path)) = &result {
                audit.summary(&format!("bytes={bytes}; path={}", path.display()));
            }
            let partial = export.recording.interrupted;
            let saved = matches!(result, Ok(Some(_)));
            audit.finish(
                match &result {
                    Ok(Some(_)) if !partial => oxideterm_audit::AuditOutcome::Succeeded,
                    Ok(None) => oxideterm_audit::AuditOutcome::Cancelled,
                    _ => oxideterm_audit::AuditOutcome::Failed,
                },
                oxideterm_audit::AuditEvidence::Lifecycle,
                None,
                saved.then_some(bytes),
            );
            if !saved {
                cx.update(|app| app.default_global::<Unsaved>().0.push_back(export));
            }
            let _ = weak.update(cx, |this, cx| {
                let (key, description, variant) = match result {
                    Ok(Some(path)) if !partial => (
                        "terminal.recording.saved",
                        Some(path.to_string_lossy().into_owned()),
                        TerminalNoticeVariant::Success,
                    ),
                    Ok(Some(path)) => (
                        "terminal.recording.interrupted",
                        Some(path.to_string_lossy().into_owned()),
                        TerminalNoticeVariant::Error,
                    ),
                    Ok(None) => (
                        "terminal.recording.pending",
                        None,
                        TerminalNoticeVariant::Default,
                    ),
                    Err(error) => (
                        "terminal.recording.save_failed",
                        Some(error),
                        TerminalNoticeVariant::Error,
                    ),
                };
                this.capture_notice(
                    TerminalNotice {
                        title: this.capture_i18n().t(key),
                        description,
                        status_text: None,
                        progress: None,
                        variant,
                    },
                    cx,
                );
                cx.notify();
            });
        })
        .detach();
    }
}
