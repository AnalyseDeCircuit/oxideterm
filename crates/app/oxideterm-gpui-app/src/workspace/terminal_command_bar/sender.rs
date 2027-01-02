// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

// Hallmark · pre-emit critique: P4 H5 E4 S5 R5 V4
// Hallmark · macrostructure: Workbench · genre: modern-minimal · tone: technical and restrained

use super::*;
use crate::workspace::terminal_command_sender::{
    CompactSuggestionMode, TerminalCommandSenderDocumentSnapshot, TerminalCommandSenderId,
    TerminalCommandSenderTarget, TerminalCommandSenderTargetScope,
};
use oxideterm_editor_core::utf16::{byte_index_for_utf16, replace_utf16};
use zeroize::Zeroizing;

use oxideterm_gpui_command_sender::{
    compact::{CompactFrame, CompactHost},
    dock::{SenderLayout, TERMINAL_SENDER_COMPACT_BACKGROUND_ALPHA},
};
use oxideterm_gpui_quick_commands::favorites::Favorites;
#[cfg(test)]
use oxideterm_gpui_quick_commands::favorites::quick_command_preview;

impl WorkspaceApp {
    pub(in crate::workspace) fn render_terminal_command_sender_panel(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let layout = SenderLayout::read(self.terminal_command_sender.read(cx));
        layout.reveal(
            self.tokens,
            self.render_terminal_command_sender_content(layout, cx),
        )
    }

    fn render_terminal_command_sender_content(
        &self,
        layout: SenderLayout,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if !layout.expanded {
            return self.sender_views.compact(&self.terminal_command_sender, cx);
        }
        layout.expanded_panel(
            &self.tokens,
            self.workspace_chrome_divider(),
            self.window_background_preferences().is_some() || self.native_vibrancy_active(),
            self.terminal_command_sender.clone(),
            self.expanded_sender(cx),
            cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                this.update_terminal_command_sender_resize(event, window, cx)
            }),
            cx.listener(|this, _, _, cx| this.finish_terminal_command_sender_resize(cx)),
        )
    }

    fn terminal_command_sender_compact_ghost_text(
        &self,
        snapshot: &TerminalCommandSenderDocumentSnapshot,
        draft: &str,
        cx: &App,
    ) -> Option<String> {
        snapshot.ghost_text(draft, |input| {
            self.active_pane(cx)
                .and_then(|pane| pane.read(cx).history_ghost_text_for_input(input))
        })
    }

    fn terminal_command_sender_compact_suggestions(
        &self,
        snapshot: &TerminalCommandSenderDocumentSnapshot,
        mode: CompactSuggestionMode,
        cx: &mut Context<Self>,
    ) -> Vec<TerminalCommandSuggestion> {
        if !snapshot.supports_suggestions() {
            return Vec::new();
        }
        if mode == CompactSuggestionMode::Automatic
            && self
                .settings_store
                .settings()
                .terminal
                .command_bar
                .smart_completion
        {
            oxideterm_gpui_terminal_tools::TerminalTools::refresh_fig_specs(
                self.terminal_tools.clone(),
                self.settings_store.path(),
                cx,
            );
        }
        let draft = self
            .terminal_command_sender
            .read(cx)
            .active_compact_draft()
            .unwrap_or_default();
        match mode {
            CompactSuggestionMode::Automatic => {
                let target = WorkspaceImeTarget::TerminalCommandSenderCompact;
                if self.marked_text_for_target(target, cx).is_some() {
                    return Vec::new();
                }
                let cursor = self
                    .ime_active_selection_offset(target)
                    .map_or(draft.len(), |offset| byte_index_for_utf16(draft, offset));
                let mut suggestions =
                    self.terminal_command_sender_quick_command_suggestions(draft, cx);
                suggestions.extend(self.terminal_command_sender_spec_suggestions(draft, cursor));
                suggestions
            }
            CompactSuggestionMode::History => {
                let draft = Zeroizing::new(draft.to_string());
                self.terminal_command_sender_visible_history_suggestions(&draft, cx)
            }
            CompactSuggestionMode::Dismissed => Vec::new(),
        }
    }

    pub(in crate::workspace) fn accept_terminal_command_sender_suggestion(
        &mut self,
        suggestion: &TerminalCommandSuggestion,
        cx: &mut Context<Self>,
    ) {
        if suggestion.insert_text.contains(['\n', '\r']) {
            let _ = self.replace_terminal_command_sender_text(suggestion.insert_text.clone(), cx);
            self.ime_marked_text = None;
            self.show_active_input_caret(cx);
            return;
        }
        let mut draft = Zeroizing::new(
            self.terminal_command_sender
                .read(cx)
                .active_compact_draft()
                .unwrap_or_default()
                .to_string(),
        );
        let replacement = suggestion.replacement.clone();
        if draft.get(replacement.clone()).is_none() {
            return;
        }
        let end = replacement.start + suggestion.insert_text.len();
        draft.replace_range(replacement, &suggestion.insert_text);
        let caret = draft[..end].encode_utf16().count();
        self.terminal_command_sender.update(cx, |sender, cx| {
            sender.replace_active_compact_text(std::mem::take(&mut *draft), cx);
        });
        let target = WorkspaceImeTarget::TerminalCommandSenderCompact;
        self.set_ime_selection_from_anchor(target, caret, caret);
        self.ime_marked_text = None;
        self.show_active_input_caret(cx);
    }

    fn expanded_sender(&self, cx: &mut Context<Self>) -> AnyElement {
        use oxideterm_gpui_command_sender::{ExpandedSender, SenderAction, SenderPanelFrame};
        let owner = cx.weak_entity();
        let frame = SenderPanelFrame {
            tokens: self.tokens,
            mono_font: settings_mono_font_family(self.settings_store.settings()),
            divider: self.workspace_chrome_divider(),
            has_background: self.window_background_preferences().is_some()
                || self.native_vibrancy_active(),
            current: {
                let raw = self.terminal_command_active_target_label(cx);
                if self.privacy_mode {
                    oxideterm_gpui_ui::mask_text_endpoints(&raw)
                } else {
                    raw
                }
            },
            targets: self.terminal_command_sender_labels(cx),
            groups: self
                .terminal_broadcast_groups()
                .iter()
                .map(|group| (group.id, group.name.clone()))
                .collect(),
        };
        ExpandedSender::new(
            self.terminal_command_sender.clone(),
            frame,
            self.i18n.clone(),
            move |action, w, cx| {
                let _ = owner.update(cx, |app, cx| match action {
                    SenderAction::Start(id) => {
                        app.start_terminal_command_sender(id, cx);
                    }
                    SenderAction::Group(id, group) => {
                        let panes = app.resolve_terminal_broadcast_group(group, cx);
                        app.terminal_command_sender
                            .update(cx, |s, cx| s.set_target_group(id, group, &panes, cx));
                    }
                    SenderAction::FocusEditor(id) => {
                        app.focus_terminal_command_sender_editor(id, w, cx)
                    }
                    SenderAction::FocusCompact => {
                        app.clear_ime_selection();
                        app.focus_compact_terminal_command_sender(w, cx);
                    }
                    SenderAction::BlurHostInput => app.prepare_command_sender_focus(cx),
                });
            },
        )
        .into_any_element()
    }

    fn terminal_command_sender_labels(&self, cx: &App) -> Vec<(PaneId, String)> {
        let host = self.tab_host.read(cx);
        let mut labels = Vec::new();
        oxideterm_gpui_terminal_tools::targets::visit_targets(host.tabs(), |_, id, session| {
            let Some(pane) = host.panes().get(&id) else {
                return;
            };
            let title = self.terminal_target_label(session, pane, cx);
            let label = format!("{title} · #{}", id.0);
            labels.push((
                id,
                if self.privacy_mode {
                    oxideterm_gpui_ui::mask_text_endpoints(&label)
                } else {
                    label
                },
            ));
        });
        labels
    }

    fn start_terminal_command_sender(
        &mut self,
        sender_id: TerminalCommandSenderId,
        cx: &mut Context<Self>,
    ) -> bool {
        let selected_group_id = self
            .terminal_command_sender
            .read(cx)
            .document_snapshots()
            .into_iter()
            .find(|document| document.id == sender_id)
            .filter(|document| document.target_scope == TerminalCommandSenderTargetScope::Group)
            .and_then(|document| document.selected_group_id);
        if let Some(group_id) = selected_group_id {
            // Resolve at run time so closed and newly opened saved sessions are reflected
            // without opening any connection on behalf of the sender.
            let targets = self.resolve_terminal_broadcast_group(group_id, cx);
            self.terminal_command_sender.update(cx, |sender, cx| {
                sender.set_target_group(sender_id, group_id, &targets, cx);
            });
        }
        let current_pane_id = self.active_pane_id(cx);
        // Only a send needs write access. Resolve live targets afresh, in tab order.
        let host = self.tab_host.read(cx);
        let mut live_panes = HashSet::new();
        let mut candidates = Vec::new();
        oxideterm_gpui_terminal_tools::targets::visit_targets(host.tabs(), |_, pane_id, _| {
            let Some(pane) = host.panes().get(&pane_id) else {
                return;
            };
            live_panes.insert(pane_id);
            let pane = pane.downgrade();
            candidates.push(TerminalCommandSenderTarget {
                pane_id,
                write: std::rc::Rc::new(move |frame, cx| {
                    use oxideterm_terminal::TerminalSenderFrame::*;
                    pane.update(cx, |pane, cx| match frame {
                        TextLine(line) => pane.send_command_sender_line(line, cx),
                        TextChunk(text) => pane.send_command_sender_text_chunk(text, cx),
                        RawBytes(bytes) => pane.send_command_sender_raw_bytes(bytes, cx),
                    })
                    .ok()
                }),
            });
        });
        self.terminal_command_sender.update(cx, |sender, cx| {
            sender.retain_live_targets(&live_panes, cx);
            sender.start(sender_id, current_pane_id, candidates, cx)
        })
    }

    pub(in crate::workspace) fn ensure_terminal_command_sender_visible(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.terminal_command_sender.update(cx, |sender, cx| {
            if !sender.is_visible() {
                sender.toggle_visible(cx);
            }
        });
    }

    pub(in crate::workspace) fn replace_terminal_command_sender_text(
        &mut self,
        text: String,
        cx: &mut Context<Self>,
    ) -> TerminalCommandSenderId {
        let was_expanded = self.terminal_command_sender.read(cx).is_expanded();
        let sender_id = self
            .terminal_command_sender
            .update(cx, |sender, cx| sender.replace_active_text(text, cx));
        if !was_expanded && self.terminal_command_sender.read(cx).is_expanded() {
            self.cleanup_after_terminal_command_sender_expand(cx);
        }
        sender_id
    }

    pub(in crate::workspace) fn append_terminal_command_sender_text(
        &mut self,
        text: &str,
        separate_with_space: bool,
        cx: &mut Context<Self>,
    ) -> TerminalCommandSenderId {
        let was_expanded = self.terminal_command_sender.read(cx).is_expanded();
        let sender_id = self.terminal_command_sender.update(cx, |sender, cx| {
            sender.append_active_text(text, separate_with_space, cx)
        });
        if !was_expanded && self.terminal_command_sender.read(cx).is_expanded() {
            self.cleanup_after_terminal_command_sender_expand(cx);
        }
        sender_id
    }

    pub(in crate::workspace) fn cleanup_after_terminal_command_sender_expand(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.close_terminal_quick_commands_panel(cx);
        self.dismiss_terminal_recording_menu();
        self.dismiss_terminal_highlight_popover();
        if self
            .terminal
            .read(cx)
            .broadcast
            .broadcast_group_editor()
            .is_none()
        {
            self.dismiss_terminal_broadcast_menu(cx);
        }
        self.ime_marked_text = None;
        self.clear_ime_selection();
    }

    pub(in crate::workspace) fn focus_terminal_command_sender_editor(
        &mut self,
        sender_id: TerminalCommandSenderId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let editor = self
            .terminal_command_sender
            .read(cx)
            .document_snapshots()
            .into_iter()
            .find(|document| document.id == sender_id)
            .map(|document| document.editor);
        if let Some(editor) = editor {
            self.prepare_command_sender_focus(cx);
            let focus_handle = editor.read(cx).focus_handle(cx);
            window.focus(&focus_handle, cx);
        }
    }

    pub(super) fn focus_compact_terminal_command_sender(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prepare_command_sender_focus(cx);
        self.terminal_command_sender.update(cx, |sender, cx| {
            sender.set_compact_focused(true, cx);
        });
        window.focus(&self.focus_handle, cx);
    }

    pub(in crate::workspace) fn focus_terminal_command_sender_input(
        &mut self,
        sender_id: TerminalCommandSenderId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let expanded = self.terminal_command_sender.read(cx).is_expanded();
        if expanded {
            self.focus_terminal_command_sender_editor(sender_id, window, cx);
            return;
        }
        self.terminal_command_sender.update(cx, |sender, cx| {
            if !sender.is_visible() {
                sender.toggle_visible(cx);
            }
        });
        self.clear_ime_selection();
        self.focus_compact_terminal_command_sender(window, cx);
    }

    pub(in crate::workspace) fn terminal_command_sender_editor_focused(
        &self,
        window: &Window,
        cx: &App,
    ) -> bool {
        let sender = self.terminal_command_sender.read(cx);
        sender.is_expanded()
            && sender.active_document_snapshot().is_some_and(|document| {
                document.editor.read(cx).focus_handle(cx).is_focused(window)
            })
    }

    pub(in crate::workspace) fn handle_compact_terminal_command_sender_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let sender = self.terminal_command_sender.read(cx);
        if !sender.is_visible() || sender.is_expanded() {
            return false;
        }
        let Some(document) = sender.active_document_snapshot() else {
            return false;
        };
        if !sender.compact_focused() {
            return false;
        }
        let mode = sender.compact_suggestion_mode();
        let suggestion_highlighted = sender.compact_suggestion_highlighted();

        let modifiers = event.keystroke.modifiers;
        match event.keystroke.key.as_str() {
            "escape" if !modifiers.platform => {
                if mode == CompactSuggestionMode::History
                    || !self
                        .terminal_command_sender_compact_suggestions(&document, mode, cx)
                        .is_empty()
                {
                    self.terminal_command_sender.update(cx, |sender, cx| {
                        sender.hide_compact_suggestions(cx);
                    });
                    return true;
                }
                self.terminal_command_sender.update(cx, |sender, cx| {
                    sender.set_compact_focused(false, cx);
                });
                self.clear_ime_selection();
                self.focus_active_pane(window, cx);
                true
            }
            "enter" if !modifiers.platform && !modifiers.shift && !modifiers.alt => {
                if let Some(index) = suggestion_highlighted {
                    let suggestions =
                        self.terminal_command_sender_compact_suggestions(&document, mode, cx);
                    if let Some(suggestion) = suggestions.get(index) {
                        self.accept_terminal_command_sender_suggestion(suggestion, cx);
                    }
                    // The candidate list may have changed since it was highlighted.
                    // Never send a command in place of the missing candidate.
                    return true;
                }
                let sender_id = document.id;
                if self.start_terminal_command_sender(sender_id, cx) {
                    self.terminal_command_sender.update(cx, |sender, cx| {
                        sender.clear_compact_text(sender_id, cx);
                    });
                    self.clear_ime_selection();
                }
                true
            }
            "enter"
                if !modifiers.platform
                    && !modifiers.control
                    && !modifiers.alt
                    && modifiers.shift =>
            {
                let target = WorkspaceImeTarget::TerminalCommandSenderCompact;
                let mut draft = Zeroizing::new(
                    self.terminal_command_sender
                        .read(cx)
                        .active_compact_draft()
                        .unwrap_or_default()
                        .to_string(),
                );
                let replacement_range = self.ime_selection_range_for_target(target, cx);
                replace_utf16(&mut draft, replacement_range, "\n");
                let sender_id =
                    self.replace_terminal_command_sender_text(std::mem::take(&mut *draft), cx);
                self.focus_terminal_command_sender_input(sender_id, window, cx);
                true
            }
            "up" | "arrowup" | "down" | "arrowdown"
                if !modifiers.platform
                    && !modifiers.control
                    && !modifiers.alt
                    && !modifiers.shift
                    && self
                        .marked_text_for_target(
                            WorkspaceImeTarget::TerminalCommandSenderCompact,
                            cx,
                        )
                        .is_none() =>
            {
                let move_down = matches!(event.keystroke.key.as_str(), "down" | "arrowdown");
                // Up still opens history until the user selects a Spec candidate.
                let mut mode = if mode == CompactSuggestionMode::Dismissed
                    || (!move_down && suggestion_highlighted.is_none())
                {
                    CompactSuggestionMode::History
                } else {
                    mode
                };
                let mut suggestions =
                    self.terminal_command_sender_compact_suggestions(&document, mode, cx);
                if suggestions.is_empty() && mode == CompactSuggestionMode::Automatic {
                    mode = CompactSuggestionMode::History;
                    suggestions =
                        self.terminal_command_sender_compact_suggestions(&document, mode, cx);
                }
                if suggestions.is_empty() {
                    return false;
                }
                self.terminal_command_sender.update(cx, |sender, cx| {
                    sender.move_compact_suggestion_selection(
                        suggestions.len(),
                        move_down,
                        mode,
                        cx,
                    );
                });
                true
            }
            "tab"
                if !modifiers.platform
                    && !modifiers.control
                    && !modifiers.alt
                    && !modifiers.shift =>
            {
                if let Some(index) = suggestion_highlighted
                    && let Some(suggestion) = self
                        .terminal_command_sender_compact_suggestions(&document, mode, cx)
                        .get(index)
                {
                    self.accept_terminal_command_sender_suggestion(suggestion, cx);
                    return true;
                }
                if self.accept_terminal_command_sender_ghost_text(&document, cx) {
                    return true;
                }
                if mode == CompactSuggestionMode::Automatic
                    && let Some(suggestion) = self
                        .terminal_command_sender_compact_suggestions(&document, mode, cx)
                        .first()
                {
                    self.accept_terminal_command_sender_suggestion(suggestion, cx);
                    return true;
                }
                false
            }
            "right" | "arrowright"
                if !modifiers.platform
                    && !modifiers.control
                    && !modifiers.alt
                    && !modifiers.shift =>
            {
                self.accept_terminal_command_sender_ghost_text(&document, cx)
            }
            _ => false,
        }
    }

    fn accept_terminal_command_sender_ghost_text(
        &mut self,
        document: &TerminalCommandSenderDocumentSnapshot,
        cx: &mut Context<Self>,
    ) -> bool {
        let target = WorkspaceImeTarget::TerminalCommandSenderCompact;
        let mut draft = Zeroizing::new(
            self.terminal_command_sender
                .read(cx)
                .active_compact_draft()
                .unwrap_or_default()
                .to_string(),
        );
        let draft_len = draft.encode_utf16().count();
        let caret_is_at_end = self
            .ime_selection_range_for_target(target, cx)
            .is_some_and(|range| range.start == draft_len && range.end == draft_len)
            && self.marked_text_for_target(target, cx).is_none();
        let Some(ghost_text) = caret_is_at_end
            .then(|| self.terminal_command_sender_compact_ghost_text(&document, &draft, cx))
            .flatten()
        else {
            return false;
        };
        draft.push_str(&ghost_text);
        let caret = draft.encode_utf16().count();
        self.terminal_command_sender.update(cx, |sender, cx| {
            sender.replace_active_compact_text(std::mem::take(&mut *draft), cx);
        });
        self.set_ime_selection_from_anchor(target, caret, caret);
        self.show_active_input_caret(cx);
        true
    }

    pub(in crate::workspace) fn update_terminal_command_sender_resize(
        &mut self,
        event: &MouseMoveEvent,
        _window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.terminal_command_sender.update(cx, |sender, cx| {
            sender.update_resize(event.position.y, event.dragging(), cx);
        });
    }

    pub(in crate::workspace) fn finish_terminal_command_sender_resize(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        self.terminal_command_sender
            .update(cx, |sender, cx| sender.finish_resize(cx));
    }

    pub(in crate::workspace) fn sync_terminal_command_sender_appearance(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let terminal_settings = &self.settings_store.settings().terminal;
        let command_bar_enabled = terminal_settings.command_bar.enabled;
        let quick_commands_enabled = terminal_settings.command_bar.quick_commands_enabled;
        let font_family = settings_mono_font_family(self.settings_store.settings()).to_string();
        let font_size = terminal_settings.font_size as f32;
        // `terminal.line_height` is a font-natural multiplier (default 0.9), whereas
        // `TextEditorView` expects an em-based CSS line-height like the IDE editor.
        let line_height = self
            .settings_store
            .settings()
            .ide
            .line_height
            .map(|value| value as f32)
            .unwrap_or_else(|| (terminal_settings.resolved_ide_line_height() as f32).max(1.5));
        let tokens = self.tokens;
        let background_active =
            self.window_background_preferences().is_some() || self.native_vibrancy_active();
        self.terminal_command_sender.update(cx, |sender, cx| {
            sender.sync_editor_appearance(
                tokens,
                font_family,
                font_size,
                line_height,
                background_active,
                cx,
            );
            if !command_bar_enabled {
                // Disabling the owning surface must not leave hidden jobs with
                // no visible stop control.
                sender.set_expanded(false, cx);
                sender.stop_all(cx);
            }
        });
        if !command_bar_enabled || !quick_commands_enabled {
            // Removing the dock's owning surface also releases any parameter draft and IME target.
            self.close_terminal_quick_commands_panel(cx);
        }
    }

    pub(in crate::workspace) fn render_terminal_quick_bar(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target = self
            .active_pane_id(cx)
            .and_then(|pane_id| self.quick_command_context_for_pane(pane_id, cx));
        self.favorites(cx).render(
            target.as_ref(),
            Self::open_quick_bar_category_picker,
            |this, command, window, cx| this.run_quick_command_model(command, window, cx),
            cx,
        )
    }
    fn favorites<'a>(&'a self, cx: &'a App) -> Favorites<'a> {
        let theme = self.tokens.ui;
        Favorites {
            tokens: self.tokens,
            i18n: &self.i18n,
            commands: &self.terminal.read(cx).quick_commands,
            category: self
                .settings_store
                .settings()
                .terminal
                .command_bar
                .quick_bar_category
                .as_deref(),
            background: self.workspace_chrome_background(theme.bg),
            border: self.workspace_chrome_divider(),
        }
    }
    pub(in crate::workspace) fn quick_bar_category_choices(
        &self,
        cx: &App,
    ) -> Vec<(Option<String>, String, LucideIcon)> {
        self.favorites(cx).choices()
    }
}

#[cfg(test)]
mod quick_command_preview_tests {
    use super::*;

    #[test]
    fn preview_preserves_short_commands_and_bounds_unicode_and_multiline_text() {
        assert_eq!(
            quick_command_preview("状态", "echo '你好'\nprintf ok").as_str(),
            "状态\necho '你好'\nprintf ok"
        );
        let exact = "中".repeat(600);
        assert_eq!(
            quick_command_preview("命令", &exact).as_str(),
            format!("命令\n{exact}")
        );
        assert_eq!(
            quick_command_preview("命令", &format!("{exact}🙂")).as_str(),
            format!("命令\n{exact}…")
        );
        assert_eq!(
            quick_command_preview("多行", "1\n2\n3\n4\n5\n6\n7\n8\n9").as_str(),
            "多行\n1\n2\n3\n4\n5\n6\n7\n8…"
        );
    }
}

impl CompactHost for WorkspaceApp {
    fn compact_frame(
        &self,
        snapshot: &TerminalCommandSenderDocumentSnapshot,
        cx: &mut Context<Self>,
    ) -> CompactFrame {
        let theme = self.tokens.ui;
        let target = WorkspaceImeTarget::TerminalCommandSenderCompact;
        let sender = self.terminal_command_sender.read(cx);
        let focused = sender.compact_focused();
        let suggestion_mode = sender.compact_suggestion_mode();
        let suggestion_highlighted = sender.compact_suggestion_highlighted();
        if !focused
            || suggestion_mode != CompactSuggestionMode::History
            || !snapshot.supports_suggestions()
        {
            self.terminal_tools.read(cx).release_history_search();
        }
        let suggestions = if focused {
            self.terminal_command_sender_compact_suggestions(snapshot, suggestion_mode, cx)
        } else {
            Vec::new()
        };
        let show_history =
            suggestion_mode == CompactSuggestionMode::History && snapshot.supports_suggestions();
        let show_suggestions = focused && (show_history || !suggestions.is_empty());

        let menu = show_suggestions.then(|| {
            self.render_terminal_command_sender_suggestions(
                &suggestions,
                suggestion_highlighted,
                show_history,
                cx,
            )
        });
        let selected_range = self.ime_selected_range_for_target(target, cx);
        let marked_text = self
            .marked_text_for_target(target, cx)
            .map(|v| Zeroizing::new(v.to_owned()));
        let active_offset = self.ime_active_offset_for_target(target, cx);
        let draft = self
            .terminal_command_sender
            .read(cx)
            .active_compact_draft()
            .unwrap_or_default();
        let ghost_text = (focused && !show_history && suggestion_highlighted.is_none())
            .then(|| self.terminal_command_sender_compact_ghost_text(snapshot, draft, cx))
            .flatten();
        let quick_commands_enabled = self
            .settings_store
            .settings()
            .terminal
            .command_bar
            .quick_commands_enabled;
        let quick_commands_open = self.terminal.read(cx).quick_commands.is_open();
        let background = if self.window_background_preferences().is_some()
            || oxideterm_gpui_ui::in_app_frosted_glass_enabled()
        {
            self.workspace_chrome_background(theme.bg)
        } else {
            rgba((theme.bg << 8) | TERMINAL_SENDER_COMPACT_BACKGROUND_ALPHA)
        };
        let terminal_settings = &self.settings_store.settings().terminal;
        CompactFrame {
            tokens: self.tokens,
            background,
            quick: (quick_commands_enabled
                && (quick_commands_open
                    || !self
                        .settings_store
                        .settings()
                        .sidebar_ui
                        .hidden_toolbar_items
                        .terminal
                        .contains(oxideterm_gpui_command_sender::toolbar::BarButton::Quick.id())))
            .then_some(quick_commands_open),
            menu,
            anchor_id: target.anchor_id(),
            caret_visible: self.input_caret.visible(),
            selected_range,
            active_offset,
            marked_text,
            ghost_text,
            font: settings_mono_font_family(self.settings_store.settings()),
            font_size: terminal_settings.font_size as f32,
        }
    }
    fn focus_input(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let target = WorkspaceImeTarget::TerminalCommandSenderCompact;
        self.focus_compact_terminal_command_sender(window, cx);
        self.ime_marked_text = None;
        self.begin_ime_selection_from_mouse_down(target, event, window, cx);
        cx.stop_propagation();
    }
    fn drag_input(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.update_ime_selection_drag_from_mouse_move(event, window, cx);
    }
    fn update_anchor(
        &mut self,
        anchor: oxideterm_gpui_ui::text_input::TextInputAnchor,
        cx: &mut Context<Self>,
    ) {
        self.update_text_input_anchor(anchor, cx);
    }
    fn compact_toolbar_action(
        &mut self,
        action: oxideterm_gpui_command_sender::toolbar::ToolbarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.toolbar_action(action, window, cx);
    }
    fn submit_compact(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(document) = self
            .terminal_command_sender
            .read(cx)
            .active_document_snapshot()
        else {
            return;
        };
        let sender_id = document.id;
        if self.start_terminal_command_sender(sender_id, cx) {
            self.terminal_command_sender.update(cx, |sender, cx| {
                sender.clear_compact_text(sender_id, cx);
            });
            self.clear_ime_selection();
        }
    }
}
