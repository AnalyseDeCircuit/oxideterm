use std::{
    env,
    sync::Arc,
    time::{Duration, Instant},
};

use gpui::{
    ClipboardItem, Context, KeyDownEvent, KeyUpEvent, Modifiers, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Pixels, ScrollEvent, TouchPhase, px,
};
use oxideterm_settings::TerminalRightClickAction;
use oxideterm_terminal::{
    GridTextExtractMode, GridTextExtractRequest, GridTextExtractResult, ObservedInputOutcome,
    TermMode, TerminalEditorApplication, TerminalEditorClipboardOperation, TerminalRow,
    TerminalSearchMatch, TerminalSnapshot,
};
use oxideterm_terminal_unicode::visual_line_for_row_if_bidi;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;
use zeroize::Zeroizing;

use super::{
    FreeTypeDragAction, FreeTypeDragState, HorizontalScrollbarDrag, HorizontalScrollbarGeometry,
    LeftMouseGesture, PendingTerminalEditorClipboard, ScrollbarDrag, ScrollbarGeometry,
    SearchReveal, SelectionHighlightCache, SmoothScrollAnimation, TerminalContextAction,
    TerminalContextMenu, TerminalKeybindings, TerminalPane, TerminalPaneEvent, TerminalShortcut,
    TmuxSeparatorDirection, TmuxSeparatorDrag,
};
use crate::command_facts::TerminalAutosuggestInputState;
use crate::terminal_ui::*;
use crate::terminal_view::*;

const MAX_CLIPBOARD_EXTRACT_BYTES: usize = 32 * 1024 * 1024;
const MAX_FREE_TYPE_SELECTION_BYTES: usize = 16 * 1024;
const MAX_FREE_TYPE_SELECTION_ROWS: usize = 128;
const TERMINAL_SELECTION_AUTOSCROLL_INTERVAL_MS: u64 = 16;
const TERMINAL_SELECTION_AUTOSCROLL_MAX_ROWS: i32 = 4;
const TERMINAL_FREE_TYPE_MAX_CURSOR_STEPS: usize = 4096;
const TERMINAL_FREE_TYPE_DRAG_THRESHOLD_PX: f32 = 5.0;
const PRIVILEGE_PROMPT_DEBUG_ENV: &str = "OXIDETERM_PRIVILEGE_DEBUG";
const FREE_TYPE_DEBUG_ENV: &str = "OXIDETERM_FREE_TYPE_DEBUG";

fn log_privilege_prompt_terminal(args: std::fmt::Arguments<'_>) {
    if env::var_os(PRIVILEGE_PROMPT_DEBUG_ENV).is_some() {
        eprintln!("[oxideterm:privilege] {args}");
    }
}

fn log_free_type_terminal(args: std::fmt::Arguments<'_>) {
    if env::var_os(FREE_TYPE_DEBUG_ENV).is_some() {
        eprintln!("[oxideterm:free-type] {args}");
    }
}

#[derive(Clone, Copy)]
struct TerminalWheelScrollDelta {
    rows: i32,
    repaint: bool,
    animate_rows: bool,
}

pub(super) enum DeferredTmuxMouse {
    Down(MouseDownEvent),
    Move(MouseMoveEvent),
    Up(MouseUpEvent),
    UpOut(MouseUpEvent),
}

impl TerminalPane {
    pub(super) fn cancel_pending_tmux_mouse(&mut self) {
        self.pending_tmux_mouse.clear();
        self.tmux_selection_pending = false;
        self.completed_tmux_selection = None;
    }

    pub(super) fn finish_tmux_mouse_selection(&mut self, selected: bool, cx: &mut Context<Self>) {
        self.tmux_selection_pending = false;
        self.completed_tmux_selection = Some(selected);
        let events = std::mem::take(&mut self.pending_tmux_mouse);
        for event in events {
            match event {
                DeferredTmuxMouse::Down(event) => self.handle_mouse_down(&event, cx),
                DeferredTmuxMouse::Move(event) => self.handle_mouse_move(&event, cx),
                DeferredTmuxMouse::Up(event) => self.handle_mouse_up(&event, cx),
                DeferredTmuxMouse::UpOut(event) => self.handle_mouse_up_out(&event, cx),
            }
        }
        self.completed_tmux_selection = None;
    }

    pub(crate) fn handle_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        self.handle_surface_key(event, None, cx)
    }

    pub(super) fn handle_surface_key(
        &mut self,
        event: &KeyDownEvent,
        window: Option<&mut gpui::Window>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.clear_terminal_hover(cx);
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;

        let repeated = event.is_held || gpui::NativeKey::current().repeat;
        if !repeated {
            self.reported_keys.forget(&event.keystroke, None);
        }
        if self.stop_line_paste() {
            cx.notify();
            if key == "escape" {
                return true;
            }
        }

        if self.tmux_prompt.is_some() {
            match key {
                "enter" if !modifiers.platform && !modifiers.control && !modifiers.alt => {
                    self.submit_tmux_prompt(cx);
                    return true;
                }
                "escape" => {
                    self.cancel_tmux_prompt(cx);
                    return true;
                }
                "backspace" if !modifiers.platform && !modifiers.control && !modifiers.alt => {
                    if let Some(prompt) = self.tmux_prompt.as_mut()
                        && let Some((index, _)) = prompt.value.grapheme_indices(true).next_back()
                    {
                        prompt.value.truncate(index);
                        cx.notify();
                    }
                    return true;
                }
                _ => {}
            }
            // Printable input is committed through GPUI's input handler. Do
            // not let unhandled prompt keys reach the tmux pane underneath.
            return false;
        }

        if self.context_menu.is_some() {
            self.dismiss_terminal_context_menu(cx);
            if key == "escape" {
                return true;
            }
        }

        if self.paste_editor.is_some() {
            return false;
        }
        if key == "enter"
            && !modifiers.platform
            && !modifiers.control
            && !modifiers.alt
            && !modifiers.shift
            && self.can_reconnect_ssh()
        {
            self.request_context_action(TerminalContextAction::Reconnect, false, cx);
            return true;
        }
        if let Some(prompt) = self.kitty_file_transmission_prompt.clone()
            && !modifiers.platform
            && !modifiers.control
            && !modifiers.alt
        {
            // Only unmodified confirmation keys may resolve the security prompt.
            match key {
                "enter" => {
                    self.resolve_kitty_file_transmission(&prompt, true, cx);
                    return true;
                }
                "escape" => {
                    self.resolve_kitty_file_transmission(&prompt, false, cx);
                    return true;
                }
                _ => {}
            }
        }
        if let Some(prompt) = self.drop_fallback_prompt.clone()
            && !modifiers.platform
            && !modifiers.control
            && !modifiers.alt
        {
            match key {
                "enter" => {
                    self.resolve_drop_fallback_prompt(&prompt, true, cx);
                    return true;
                }
                "escape" => {
                    self.resolve_drop_fallback_prompt(&prompt, false, cx);
                    return true;
                }
                _ => {}
            }
        }
        if self.pending_drop_upload.is_some()
            && key == "escape"
            && !modifiers.platform
            && !modifiers.control
            && !modifiers.alt
        {
            self.invalidate_drop_fallback_state();
            cx.notify();
            return true;
        }

        let has_privilege_prompt_inline_hint = self.privilege_prompt_inline_hint.is_some();
        let privilege_prompt_submit = privilege_prompt_enter_requests_submit(
            key,
            modifiers,
            has_privilege_prompt_inline_hint,
        );
        if key == "enter" && !modifiers.platform && !modifiers.control && !modifiers.alt {
            log_privilege_prompt_terminal(format_args!(
                "pane enter: shift={} has_inline_hint={} submit_request={}",
                modifiers.shift, has_privilege_prompt_inline_hint, privilege_prompt_submit
            ));
        }
        if privilege_prompt_submit {
            // The workspace owns secret lookup and PTY writes. The terminal
            // captures Enter before it becomes a normal newline, but only
            // after Workspace confirms the active scope has one fillable
            // credential and mirrors that as the visible inline hint.
            self.privilege_prompt_submit_requested = true;
            cx.emit(TerminalPaneEvent::PrivilegePromptSubmitRequested);
            cx.notify();
            return true;
        }

        // AltGr (including Shift+AltGr) can look like a configured Control+Alt chord.
        let printable_altgr = !modifiers.platform
            && modifiers.control
            && modifiers.alt
            && event
                .keystroke
                .key_char
                .as_deref()
                .is_some_and(|text| !text.is_empty() && !text.chars().any(char::is_control));
        if !self.modem_transfer_active()
            && (self.marked_text.is_some()
                || printable_altgr
                || (event.prefer_character_input
                    && oxideterm_gpui_terminal_view::input::application_keypad(
                        &event.keystroke,
                        self.terminal.lock().mode(),
                    )
                    .is_none()))
        {
            return false;
        }
        if self.handle_terminal_autosuggest_key(&event.keystroke, cx) {
            return true;
        }

        let bindings = cx.try_global::<TerminalKeybindings>();
        let legacy = bindings.is_none();
        let configured = bindings.and_then(|bindings| bindings.resolve(&event.keystroke));
        if matches!(
            configured,
            Some(TerminalShortcut::Terminate | TerminalShortcut::Kill)
        ) || (legacy && modifiers.platform && modifiers.shift && key.eq_ignore_ascii_case("k"))
        {
            let result = if configured == Some(TerminalShortcut::Kill) || (legacy && modifiers.alt)
            {
                self.terminal.lock().kill_active_task()
            } else {
                self.terminal.lock().terminate_active_task()
            };
            if result.is_ok() {
                cx.notify();
            }
            return true;
        }

        if self.long_line_view_active() && modifiers.platform && matches!(key, "home" | "end") {
            self.apply_scroll_action(
                if key == "home" {
                    TerminalScrollAction::Top
                } else {
                    TerminalScrollAction::Bottom
                },
                cx,
            );
            return true;
        }

        if key == "end" && modifiers.platform {
            self.cancel_search_reveal();
            self.search_navigation_needs_viewport_anchor = true;
            let snapshot = {
                let mut terminal = self.terminal.lock();
                terminal.scroll_to_bottom();
                terminal.snapshot_consuming_damage()
            };
            self.clear_smooth_scroll_remainder();
            self.snapshot = self.stamp_snapshot(snapshot);
            cx.notify();
            return true;
        }

        if key == "home" && modifiers.platform {
            self.cancel_search_reveal();
            self.search_navigation_needs_viewport_anchor = true;
            let snapshot = {
                let mut terminal = self.terminal.lock();
                terminal.scroll_to_top();
                terminal.snapshot_consuming_damage()
            };
            self.clear_smooth_scroll_remainder();
            self.snapshot = self.stamp_snapshot(snapshot);
            cx.notify();
            return true;
        }

        let mode = self.terminal.lock().mode();
        if self.modem_transfer_active()
            && key.eq_ignore_ascii_case("c")
            && modifiers.control
            && !modifiers.alt
            && !modifiers.platform
            && !modifiers.shift
        {
            // Cancel an active or negotiating modem transfer with protocol abort
            // bytes instead of letting smart copy or raw 0x03 leave lrzsz stuck.
            self.cancel_active_modem_transfer(cx);
            return true;
        }
        // A configured command owns its chord. For a matching edit action the editor
        // integration still prepares the paste before the ordinary terminal path.
        if let Some(shortcut) =
            free_type_clipboard_shortcut(key, modifiers, cfg!(target_os = "macos"))
            && shortcut.accepts_binding(configured, cfg!(target_os = "windows"))
            && (self.handle_editor_free_type_clipboard_shortcut(shortcut, mode, cx)
                || self.handle_free_type_clipboard_shortcut(shortcut, mode, cx))
        {
            return true;
        }
        match configured {
            Some(TerminalShortcut::SelectAll) => {
                self.select_all(cx);
                return true;
            }
            Some(TerminalShortcut::CopyAll) => {
                self.copy_all(cx);
                return true;
            }
            _ => {}
        }
        if configured == Some(TerminalShortcut::Copy)
            || (legacy && is_legacy_terminal_copy_shortcut(key, modifiers))
        {
            // Preserve the long-standing terminal convention without consuming plain Insert.
            self.copy_to_clipboard(cx);
            return true;
        }
        if configured == Some(TerminalShortcut::Paste)
            || (legacy && is_legacy_terminal_paste_shortcut(key, modifiers))
        {
            // Clipboard paste must be handled before Insert is encoded as a terminal sequence.
            self.paste_from_clipboard(cx);
            return true;
        }
        if legacy && is_platform_copy_shortcut(event) {
            // macOS terminals reserve Cmd+C for copy; Ctrl+C remains the
            // protocol interrupt path below.
            self.copy_current_selection_or_snapshot(cx);
            return true;
        }

        if self.settings.smart_copy
            && is_smart_copy_shortcut(event)
            && smart_copy_selection_is_owned_by_terminal_ui(mode)
            && self.copy_selection_to_clipboard_if_present(cx)
        {
            return true;
        }

        // Shells may enable application cursor mode too; only alternate-screen applications
        // and negotiated keyboard protocols bypass these shell editing shortcuts.
        if !self.modem_transfer_active()
            && !mode.intersects(
                TermMode::ALT_SCREEN
                    | TermMode::KITTY_KEYBOARD_PROTOCOL
                    | TermMode::WIN32_INPUT
                    | TermMode::MODIFY_OTHER_KEYS
                    | TermMode::MODIFY_OTHER_KEYS_ALL
                    | TermMode::MODIFY_OTHER_KEYS_UNMODIFIED,
            )
        {
            let sequence: Option<&[u8]> = match configured {
                Some(TerminalShortcut::WordBackward) => Some(b"\x1bb"),
                Some(TerminalShortcut::WordForward) => Some(b"\x1bf"),
                _ => None,
            };
            if let Some(sequence) = sequence {
                self.send_user_protocol_bytes(sequence, cx);
                return true;
            }
        }

        let scroll = match configured {
            Some(TerminalShortcut::PageUp) => Some(TerminalScrollAction::PageUp),
            Some(TerminalShortcut::PageDown) => Some(TerminalScrollAction::PageDown),
            Some(TerminalShortcut::LineUp) => Some(TerminalScrollAction::LineUp),
            Some(TerminalShortcut::LineDown) => Some(TerminalScrollAction::LineDown),
            Some(TerminalShortcut::Top) => Some(TerminalScrollAction::Top),
            Some(TerminalShortcut::Bottom) => Some(TerminalScrollAction::Bottom),
            None if self.long_line_view_active() && modifiers == Modifiers::default() => {
                match key {
                    "pageup" => Some(TerminalScrollAction::PageUp),
                    "pagedown" => Some(TerminalScrollAction::PageDown),
                    "home" => Some(TerminalScrollAction::Top),
                    "end" => Some(TerminalScrollAction::Bottom),
                    _ => None,
                }
            }
            _ if legacy => oxideterm_terminal_scroll_action(&event.keystroke),
            _ => None,
        };
        if let Some(action) = scroll {
            self.apply_scroll_action(action, cx);
            return true;
        }

        if self.modem_transfer_active() {
            // Suppress ordinary keystrokes (Enter, arrows, etc.) while an in-band
            // modem transfer owns the byte stream so stray input cannot corrupt frames.
            return true;
        }

        if free_type_delete_key_requests_selection_delete(key, modifiers) {
            if self.delete_editor_free_type_selection_if_active(mode, cx)
                || self.delete_free_type_selection_if_active(mode, cx)
            {
                return true;
            }
        }

        // Only a focused surface can request consent. Unfocused forwarding,
        // synthetic input and negotiated keyboard protocols retain their own semantics.
        if !modifiers.control
            && !modifiers.platform
            && !mode.intersects(
                TermMode::KITTY_KEYBOARD_PROTOCOL | TermMode::WIN32_INPUT | TermMode::VT52,
            )
            && let Some(number) = key.strip_prefix('f').and_then(|n| n.parse::<u8>().ok())
            && let Some(window) = window
            && self.terminal_accepts_input()
        {
            let (shift, alt) = (modifiers.shift, modifiers.alt);
            let definition = self.terminal.lock().function_key(number, shift, alt);
            if let Some(data) = definition {
                let [message, cancel, send] = &self.preferences.function_key_prompt;
                if event.is_held || message.is_empty() {
                    return true;
                }
                // No terminal-supplied control characters may reach the prompt.
                let detail = zeroize::Zeroizing::new(
                    data.iter()
                        .flat_map(|b| std::ascii::escape_default(*b))
                        .map(char::from)
                        .collect::<String>(),
                );
                let response = window.prompt(
                    gpui::PromptLevel::Warning,
                    message,
                    Some(detail.as_str()),
                    &[
                        gpui::PromptButton::cancel(cancel.clone()),
                        gpui::PromptButton::new(send.clone()),
                    ],
                    cx,
                );
                let approved = Arc::downgrade(&data);
                cx.spawn(async move |pane, cx| {
                    if response.await.ok() != Some(1) {
                        return;
                    }
                    let _ = pane.update(cx, |pane, cx| {
                        if !pane.terminal_accepts_input() || pane.modem_transfer_active() {
                            return;
                        }
                        let Some(data) = approved.upgrade() else {
                            return;
                        };
                        let len = data.len();
                        let sent = pane
                            .terminal
                            .lock()
                            .write_function_key(number, shift, alt, data)
                            .is_ok();
                        pane.audit_terminal_data_send("decudk", len, sent);
                        if sent {
                            pane.last_terminal_input = Instant::now();
                            pane.reset_cursor_blink(cx);
                            cx.notify();
                        }
                    });
                })
                .detach();
                return true;
            }
        }
        let kind = if repeated {
            KittyKeyEventType::Repeat
        } else {
            KittyKeyEventType::Press
        };
        let stroke = &event.keystroke;
        let Some(encoded) = encode_key(
            stroke,
            mode,
            !cfg!(target_os = "macos"),
            self.settings.backspace_sequence,
            self.settings.delete_sequence,
            kind,
        ) else {
            return false;
        };
        let logical = encoded.logical(
            stroke,
            mode,
            self.settings.backspace_sequence,
            self.settings.delete_sequence,
        );
        let semantic = logical.as_bytes();
        let secret = self.input_answers_privilege_prompt(semantic);
        if self.send_user_encoded_key_without_broadcast(
            semantic,
            Some(encoded.bytes.as_bytes()),
            cx,
        ) == Some(true)
        {
            let forwarded = !secret
                && self.input_broadcaster.as_ref().is_some_and(|send| {
                    let key = super::BroadcastKey {
                        stroke,
                        event: kind,
                        source: cx.entity_id(),
                    };
                    send(
                        super::TerminalBroadcastInputKind::Protocol,
                        semantic,
                        Some(key),
                        cx,
                    )
                });
            self.reported_keys
                .delivered(stroke, mode, &encoded, None, forwarded);
        }
        true
    }

    pub(super) fn deliver_broadcast_key(
        &mut self,
        key: super::BroadcastKey<'_>,
        semantic: &[u8],
        cx: &mut Context<Self>,
    ) -> bool {
        if self.modem_transfer_active() || !self.terminal_accepts_input() {
            return false;
        }
        let source = Some(key.source);
        if key.event == KittyKeyEventType::Press {
            self.reported_keys.forget(key.stroke, source);
        }
        let mode = self.terminal.lock().mode();
        if let Some(encoded) = encode_key(
            key.stroke,
            mode,
            !cfg!(target_os = "macos"),
            self.settings.backspace_sequence,
            self.settings.delete_sequence,
            key.event,
        ) {
            let result = self.send_user_encoded_key_without_broadcast(
                semantic,
                Some(encoded.bytes.as_bytes()),
                cx,
            );
            if result == Some(true) {
                self.reported_keys
                    .delivered(key.stroke, mode, &encoded, source, false);
            }
            return result.is_some();
        }
        // A plain target can accept text, never the source's negotiated envelope.
        if let Some(text) = key
            .stroke
            .key_char
            .as_deref()
            .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
        {
            return self.commit_text_without_broadcast(text, cx);
        }
        !semantic.is_empty()
            && !semantic.starts_with(b"\x1b[")
            && self.send_user_protocol_bytes_without_broadcast(semantic, cx)
    }

    fn handle_terminal_autosuggest_key(
        &mut self,
        keystroke: &gpui::Keystroke,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = keystroke.key.as_str();
        let modifiers = keystroke.modifiers;
        if !self.preferences.autosuggest_enabled || self.input_tracker.value.is_empty() {
            self.autosuggest_selected_index = None;
            return false;
        }
        let bindings = cx.try_global::<TerminalKeybindings>();
        let selection = bindings
            .and_then(|bindings| bindings.resolve(keystroke))
            .or_else(|| {
                (bindings.is_none()
                    && modifiers.alt
                    && !modifiers.shift
                    && !modifiers.control
                    && !modifiers.platform)
                    .then(|| match key {
                        "up" => Some(TerminalShortcut::SuggestPrevious),
                        "down" => Some(TerminalShortcut::SuggestNext),
                        _ => None,
                    })
                    .flatten()
            });
        // Resolve custom navigation first. Ordinary typing and an unselected
        // Enter must never wait for a history scan before reaching the PTY.
        let navigate = matches!(
            selection,
            Some(TerminalShortcut::SuggestNext | TerminalShortcut::SuggestPrevious)
        );
        if !navigate
            && (modifiers.platform
                || modifiers.control
                || modifiers.alt
                || !matches!(key, "escape" | "up" | "down" | "enter" | "delete")
                || (matches!(key, "enter" | "delete") && self.autosuggest_selected_index.is_none()))
        {
            return false;
        }
        let candidates = self.terminal_autosuggest_candidates();
        if candidates.is_empty() {
            self.autosuggest_selected_index = None;
            if !navigate && key == "escape" {
                self.close_suggestion_popup();
            }
            return false;
        }
        match selection {
            Some(TerminalShortcut::SuggestNext) => {
                self.autosuggest_selected_index = Some(
                    self.autosuggest_selected_index
                        .map(|i| (i + 1) % candidates.len())
                        .unwrap_or(0),
                );
            }
            Some(TerminalShortcut::SuggestPrevious) => {
                self.autosuggest_selected_index = Some(
                    self.autosuggest_selected_index
                        .and_then(|i| i.checked_sub(1))
                        .unwrap_or(candidates.len() - 1),
                );
            }
            _ => {
                return self.handle_terminal_autosuggest_action(key, modifiers, &candidates, cx);
            }
        }
        self.suggestion_popup = super::SuggestionPopup::Open;
        self.autosuggest_scroll
            .scroll_to_item(self.autosuggest_selected_index.unwrap_or(0));
        cx.notify();
        true
    }

    fn handle_terminal_autosuggest_action(
        &mut self,
        key: &str,
        modifiers: Modifiers,
        candidates: &[crate::command_facts::TerminalAutosuggestCandidate],
        cx: &mut Context<Self>,
    ) -> bool {
        if modifiers.platform || modifiers.control {
            return false;
        }
        match key {
            "escape" if !modifiers.alt => {
                self.dismiss_terminal_autosuggest(cx);
                true
            }
            "down" | "up" if !modifiers.alt => {
                // Shell line editors own unmodified arrows for history and
                // completion menus; hiding our overlay keeps that handoff clear.
                self.dismiss_terminal_autosuggest(cx);
                false
            }
            "delete" if modifiers.shift && !modifiers.alt => {
                let Some(index) = self.autosuggest_selected_index else {
                    return false;
                };
                let Some(candidate) = candidates.get(index) else {
                    self.autosuggest_selected_index = None;
                    return false;
                };
                if !matches!(
                    candidate.kind,
                    crate::command_facts::TerminalAutosuggestCandidateKind::History
                ) {
                    return false;
                }
                let command = Zeroizing::new(candidate.command.clone());
                self.remove_terminal_autosuggest_command(&command, cx);
                true
            }
            "enter" if !modifiers.shift && !modifiers.alt => {
                let Some(index) = self.autosuggest_selected_index else {
                    // WindTerm leaves the list unselected so Enter keeps the shell's normal meaning.
                    return false;
                };
                let Some(candidate) = candidates.get(index).cloned() else {
                    self.autosuggest_selected_index = None;
                    return false;
                };
                self.accept_terminal_autosuggest_candidate(&candidate, true, cx);
                // Failed validation must not turn suggestion acceptance into a plain Enter.
                self.autosuggest_selected_index = None;
                cx.notify();
                true
            }
            _ => false,
        }
    }

    pub fn handle_unfocused_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        if self.paste_editor.is_some() {
            // Unhandled editor characters must reach its platform input handler, not the PTY.
            return false;
        }
        if self.focused {
            // Focused printable input is committed by the platform input
            // handler after keydown; forwarding it here would duplicate text.
            return false;
        }

        // Workspace can temporarily own focus while the terminal pane remains
        // the visible active shell. Reuse the pane encoder so Tab, Backspace,
        // and other protocol keys keep the same behavior as focused input.
        if self.handle_key(event, cx) {
            return true;
        }

        let modifiers = event.keystroke.modifiers;
        if modifiers.platform || modifiers.control || modifiers.alt {
            return false;
        }

        // Printable text normally arrives through the focused platform input
        // handler. Forward its key text explicitly when Workspace temporarily
        // owns focus, while leaving shortcuts and IME composition untouched.
        if let Some(text) = event
            .keystroke
            .key_char
            .as_deref()
            .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
        {
            self.commit_text(text, cx);
            return true;
        }

        // Some platforms omit key_char for an unmodified Space key.
        if matches!(event.keystroke.key.as_str(), "space" | " ") {
            self.commit_text(" ", cx);
            return true;
        }

        false
    }

    pub(crate) fn handle_key_up(&mut self, event: &KeyUpEvent, cx: &mut Context<Self>) {
        self.release_key(&event.keystroke, None, cx);
    }

    pub(super) fn release_key(
        &mut self,
        stroke: &gpui::Keystroke,
        source: Option<gpui::EntityId>,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.reported_keys.is_empty() {
            return false;
        }
        if self.modem_transfer_active() || !self.terminal_accepts_input() {
            self.reported_keys.forget(stroke, source);
            return false;
        }
        let mode = self.terminal.lock().mode();
        let (wire, forwarded) = self.reported_keys.release(stroke, mode, source);
        if forwarded
            && source.is_none()
            && let Some(send) = &self.input_broadcaster
        {
            let key = super::BroadcastKey {
                stroke,
                event: KittyKeyEventType::Release,
                source: cx.entity_id(),
            };
            send(
                super::TerminalBroadcastInputKind::Protocol,
                &[],
                Some(key),
                cx,
            );
        }
        wire.is_some_and(|wire| self.send_protocol_bytes(wire.as_bytes(), cx))
    }

    pub(crate) fn handle_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        self.clear_terminal_hover(cx);
        // Terminal menu payloads include row-local command marks and target
        // points; any scroll makes that semantic snapshot stale.
        if self.context_menu.take().is_some() {
            self.context_menu_presence.reopen();
            cx.notify();
        }
        if self.handle_horizontal_scroll(event, cx) {
            return;
        }
        let mode = self.terminal.lock().mode();
        let report_mouse = mouse_mode(mode, event.modifiers.shift);
        let alternate = mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL)
            && !event.modifiers.shift;
        // Mouse reporting and alternate scroll forward wheel steps to the
        // application. Never turn one page into a burst of protocol writes.
        let scroll_multiplier = if report_mouse {
            1.0
        } else if matches!(event.delta, gpui::ScrollDelta::Pages(_)) {
            if alternate {
                1.0
            } else {
                self.snapshot.rows.saturating_sub(1).max(1) as f32
            }
        } else {
            TERMINAL_SCROLL_MULTIPLIER
        };
        let Some(scroll_delta) = self.determine_scroll_delta(event, scroll_multiplier) else {
            return;
        };
        self.cancel_search_reveal();
        self.search_navigation_needs_viewport_anchor = true;

        if report_mouse {
            self.clear_smooth_scroll_animation();
            let rows = scroll_delta.rows;
            if rows == 0 {
                return;
            }
            let point = self.report_point(event.position, mode);
            let report_count = rows.unsigned_abs().max(1);
            if let Some(report) = mouse_scroll_report(point, event, mode) {
                for _ in 0..report_count {
                    self.send_protocol_bytes(&report, cx);
                }
            }
            return;
        }

        if alternate {
            self.clear_smooth_scroll_animation();
            if scroll_delta.rows == 0 {
                return;
            }
            let bytes = alt_scroll(scroll_delta.rows);
            self.send_protocol_bytes(&bytes, cx);
            return;
        }

        self.show_scrollbar(cx);
        if self.long_line_view_active() {
            if scroll_delta.rows != 0 {
                self.move_logical_rows(scroll_delta.rows.saturating_neg());
                cx.notify();
            }
            return;
        }
        if scroll_delta.rows == 0 {
            let clamped_remainder = self.clamp_smooth_scroll_remainder_to_bounds();
            if scroll_delta.repaint || clamped_remainder {
                cx.notify();
            }
            return;
        }

        let previous_offset = self.visible_scroll_offset();
        let snapshot_started = self.preferences.show_performance_overlay.then(Instant::now);
        if self.folding_active() {
            let offset = self
                .pending_fold_offset()
                .unwrap_or(previous_offset)
                .saturating_add_signed(terminal_scroll_delta(scroll_delta.rows) as isize)
                .min(self.visible_scroll_history());
            self.scroll_fold_to_offset(offset);
        } else {
            let delta = terminal_scroll_delta(scroll_delta.rows);
            // Pending overwrites must prune selection before scrolling repaints.
            let snapshot = self
                .terminal
                .lock()
                .scroll_lines_snapshot_incremental(delta, &self.snapshot);
            self.snapshot = self.stamp_snapshot(snapshot);
            self.snapshot_dirty = false;
        }
        if let Some(snapshot_started) = snapshot_started {
            // This includes the synchronous viewport snapshot used by both precise touchpads and
            // discrete wheels; overscan animation snapshots update the same diagnostic counter.
            self.render_stats.scroll_snapshot_micros = snapshot_started
                .elapsed()
                .as_micros()
                .min(u128::from(u64::MAX))
                as u64;
            self.render_stats.scroll_snapshot_count =
                self.render_stats.scroll_snapshot_count.saturating_add(1);
        }
        let next_offset = self.visible_scroll_offset();
        if next_offset == previous_offset {
            self.clear_smooth_scroll_remainder();
            cx.notify();
            return;
        }
        let applied_rows = if next_offset >= previous_offset {
            (next_offset - previous_offset) as f32
        } else {
            -((previous_offset - next_offset) as f32)
        };
        if scroll_delta.animate_rows {
            self.start_smooth_scroll_row_animation(applied_rows);
        }
        let clamped_remainder = self.clamp_smooth_scroll_remainder_to_bounds();
        if scroll_delta.repaint || clamped_remainder || applied_rows.abs() > f32::EPSILON {
            cx.notify();
        }
    }

    fn handle_horizontal_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) -> bool {
        let max_scroll = self.terminal_horizontal_scroll_limit();
        if max_scroll <= px(0.0) {
            return false;
        }

        let width = self.bounds.map_or(px(0.), |bounds| bounds.size.width);
        let delta = event
            .delta
            .pixel_delta_for_viewport(self.metrics.line_height, gpui::size(width, width));
        let delta_x = f32::from(delta.x);
        let delta_y = f32::from(delta.y);
        let requested_delta = if delta_x.abs() > delta_y.abs() {
            delta.x
        } else if event.modifiers.shift && delta_y.abs() > f32::EPSILON {
            delta.y
        } else {
            return false;
        };
        let next_offset =
            (self.horizontal_scroll_offset_px - requested_delta).clamp(px(0.0), max_scroll);
        if next_offset != self.horizontal_scroll_offset_px {
            self.set_horizontal_offset(next_offset);
            cx.notify();
        }
        cx.stop_propagation();
        true
    }

    pub(super) fn clear_smooth_scroll_remainder(&mut self) -> bool {
        let had_remainder = f32::from(self.scroll_input_remainder_px).abs() > f32::EPSILON;
        self.scroll_input_remainder_px = px(0.0);
        self.clear_smooth_scroll_animation() || had_remainder
    }

    pub(super) fn clear_smooth_scroll_animation(&mut self) -> bool {
        // Application mouse and alternate-scroll input must accumulate sub-row touchpad deltas.
        let had_animation = f32::from(self.smooth_scroll_offset_px).abs() > f32::EPSILON
            || self.smooth_scroll_animation.is_some();
        self.smooth_scroll_offset_px = px(0.0);
        self.smooth_scroll_animation = None;
        had_animation
    }

    fn start_smooth_scroll_row_animation(&mut self, applied_rows: f32) {
        let now = Instant::now();
        let _ = self.advance_smooth_scroll_animation(now);
        // The backend owns the integer target while the pane keeps the current visual position.
        // Repeated wheel events move that target without snapping an in-flight animation.
        self.smooth_scroll_offset_px -= px(applied_rows * self.metrics.line_height_f32());
        self.smooth_scroll_animation = Some(SmoothScrollAnimation {
            started_at: now,
            start_offset_px: self.smooth_scroll_offset_px,
        });
        self.wake_terminal_scheduler();
    }

    pub(super) fn clamp_smooth_scroll_remainder_to_bounds(&mut self) -> bool {
        let remainder = f32::from(self.smooth_scroll_offset_px);
        let at_bottom = self.visible_scroll_offset() == 0;
        let at_top = self.visible_scroll_offset() >= self.visible_scroll_history();
        if (at_bottom && remainder < 0.0) || (at_top && remainder > 0.0) {
            return self.clear_smooth_scroll_remainder();
        }
        false
    }

    fn determine_scroll_delta(
        &mut self,
        event: &ScrollEvent,
        scroll_multiplier: f32,
    ) -> Option<TerminalWheelScrollDelta> {
        match event.touch_phase {
            TouchPhase::Started if !event.delta.precise() => Some(TerminalWheelScrollDelta {
                rows: 0,
                repaint: self.clear_smooth_scroll_remainder(),
                animate_rows: false,
            }),
            TouchPhase::Started | TouchPhase::Moved => {
                let precise = event.delta.precise();
                if precise && self.smooth_scroll_animation.is_some() {
                    let _ = self.advance_smooth_scroll_animation(Instant::now());
                    // Preserve the current visual position when a touchpad takes over a wheel
                    // animation, then normalize it through the same row accumulator below.
                    self.scroll_input_remainder_px = self.smooth_scroll_offset_px;
                    self.smooth_scroll_animation = None;
                }
                let line_height = self.metrics.line_height;
                let previous_visual_offset = self.smooth_scroll_offset_px;
                // Precise begin events may carry the first touchpad delta. Preserve the existing
                // fractional position so a new gesture continues without a one-frame snap.
                self.scroll_input_remainder_px +=
                    event.delta.pixel_delta(line_height).y * scroll_multiplier;
                let rows = (self.scroll_input_remainder_px / line_height) as i32;
                if rows != 0 {
                    self.scroll_input_remainder_px -=
                        px(rows as f32 * self.metrics.line_height_f32());
                }
                let smooth_scroll = self.settings.smooth_scroll && !self.long_line_view_active();
                if smooth_scroll && precise {
                    self.smooth_scroll_offset_px = self.scroll_input_remainder_px;
                } else if !smooth_scroll {
                    self.smooth_scroll_offset_px = px(0.0);
                    self.smooth_scroll_animation = None;
                }
                Some(TerminalWheelScrollDelta {
                    rows,
                    repaint: smooth_scroll
                        && precise
                        && self.smooth_scroll_offset_px != previous_visual_offset,
                    animate_rows: smooth_scroll && rows != 0 && !precise,
                })
            }
            TouchPhase::Ended => None,
            TouchPhase::Cancelled => Some(TerminalWheelScrollDelta {
                rows: 0,
                repaint: self.clear_smooth_scroll_remainder(),
                animate_rows: false,
            }),
        }
    }

    fn snapshot_text(&self) -> String {
        snapshot_text_from_rows(&self.snapshot.lines)
    }
    /// The longest prompt probes inspect 16 lines or 8001 trailing characters.
    /// Include a spare row because str::lines omits the final empty line.
    pub fn with_context_tail<T>(&self, read: impl FnOnce(&str) -> T) -> T {
        let mut cache = self.context_tail.borrow_mut();
        if cache.0 != self.snapshot_generation {
            let lines = &self.snapshot.lines;
            let mut chars = 0;
            let mut start = lines.len();
            for row in lines.iter().rev() {
                start -= 1;
                let mut trailing = true;
                for (_, cell) in row.text_cells().rev() {
                    for c in std::iter::once(cell.ch)
                        .chain(cell.zerowidth().chars())
                        .rev()
                    {
                        if trailing && c.is_whitespace() {
                            continue;
                        }
                        trailing = false;
                        chars += 1;
                    }
                }
                if chars >= 8001 && lines.len() - start >= 17 {
                    break;
                }
                chars += 1;
            }
            *cache = (
                self.snapshot_generation,
                zeroize::Zeroizing::new(snapshot_text_from_rows(&lines[start..])),
            );
        }
        read(&cache.1)
    }

    pub fn visible_text_snapshot(&self) -> String {
        self.snapshot_text()
    }

    pub fn public_mcp_input_stamp(&self) -> Option<[u64; 4]> {
        let terminal = self.terminal.lock();
        if !terminal.kind().supports_observed_input()
            || !self.terminal_accepts_input_with_interactive_state(terminal.is_interactive())
        {
            return None;
        }
        let (input, backend, screen) = terminal.interaction_version()?;
        Some([input, backend, screen, self.privilege_prompt_generation()])
    }

    pub fn public_mcp_live_screen(&self) -> (TerminalSnapshot, bool, Option<[u64; 4]>) {
        // The render cache may predate the last keystroke. Only bind an input
        // observation to a viewport read from the same backend and screen.
        let terminal = self.terminal.lock();
        let before = terminal.interaction_version();
        let screen = terminal.snapshot();
        let alternate = terminal.mode().contains(TermMode::ALT_SCREEN);
        let stamp = before
            .filter(|v| {
                terminal.kind().supports_observed_input()
                    && self.terminal_accepts_input_with_interactive_state(terminal.is_interactive())
                    && Some(*v) == terminal.interaction_version()
            })
            .map(|(input, backend, buffer)| {
                [input, backend, buffer, self.privilege_prompt_generation()]
            });
        (screen, alternate, stamp)
    }

    pub fn public_mcp_screen_text(snapshot: &TerminalSnapshot) -> String {
        snapshot_text_from_rows(&snapshot.lines)
    }

    pub fn send_approved_mcp_input(
        &mut self,
        input: &[u8],
        is_text: bool,
        expected: Option<[u64; 4]>,
        cancellation: tokio_util::sync::CancellationToken,
        cx: &mut Context<Self>,
    ) -> gpui::Task<ObservedInputOutcome> {
        use ObservedInputOutcome::{Accepted, Rejected};
        if cancellation.is_cancelled() || input.is_empty() || !self.terminal_accepts_input() {
            return gpui::Task::ready(Rejected);
        }
        let mut terminal = self.terminal.lock();
        if !terminal.kind().supports_observed_input()
            || !terminal.is_interactive()
            || expected.is_some_and(|[input, backend, screen, prompt]| {
                self.privilege_prompt_generation() != prompt
                    || terminal.interaction_version() != Some((input, backend, screen))
            })
        {
            return gpui::Task::ready(Rejected);
        }
        let Some(version) = expected
            .map(|[input, backend, screen, _]| (input, backend, screen))
            .or_else(|| terminal.interaction_version())
        else {
            return gpui::Task::ready(Rejected);
        };
        // Approval covers these exact bytes, not plugin replacement or broadcast.
        let Ok(receipt) = terminal.write_observed_input(input, is_text, version, cancellation)
        else {
            return gpui::Task::ready(Rejected);
        };
        drop(terminal);
        let input = Zeroizing::new(input.to_vec());
        cx.spawn(async move |pane, cx| {
            let outcome = receipt.await.unwrap_or(Rejected);
            if outcome == Accepted {
                let _ = pane.update(cx, |pane, cx| pane.observe_accepted_mcp_input(&input, cx));
            }
            outcome
        })
    }

    fn observe_accepted_mcp_input(&mut self, input: &[u8], cx: &mut Context<Self>) {
        let now = Instant::now();
        self.observe_privilege_input("mcp", input, now, cx);
        self.last_terminal_input = now;
        self.reset_cursor_blink(cx);
        self.restore_live_output_after_user_input();
        cx.notify();
    }

    pub fn privilege_prompt_text_snapshot(&self) -> String {
        privilege_prompt_text_from_snapshot(&self.snapshot)
    }

    pub fn ai_buffer_snapshot(&self) -> String {
        // Match Tauri's terminal registry buffer getter for AI tools: this
        // includes recent scrollback instead of only the visible viewport.
        self.terminal.lock().buffer_text()
    }

    pub fn ai_screen_snapshot(&self) -> oxideterm_terminal::TerminalSnapshot {
        // AI tool observation mirrors Tauri's terminal registry screen reader:
        // expose a read-only viewport snapshot without letting GPUI types leak
        // into the orchestrator tool payload.
        self.snapshot.clone()
    }

    pub fn ai_screen_is_alternate_buffer(&self) -> bool {
        // Tauri's readScreen reports whether xterm is currently using the
        // alternate buffer, which is important for TUI-oriented AI actions.
        self.terminal.lock().mode().contains(TermMode::ALT_SCREEN)
    }

    pub(super) fn copy_current_selection_or_snapshot(&mut self, cx: &mut Context<Self>) {
        let had_selection = self.has_selection();
        let text = match self.selected_text() {
            Some(text) if !text.is_empty() => text,
            // A rejected selection must never silently turn into a viewport copy.
            _ if had_selection => return,
            _ if self.folding_active() => {
                let (snapshot, _) = self.painted_viewport();
                snapshot_text_from_rows(&snapshot.lines)
            }
            _ => self.snapshot_text(),
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        if had_selection && !self.settings.keep_selection_on_copy {
            self.set_selection(None);
            cx.notify();
        }
    }

    pub(super) fn copy_from_platform_shortcut(&mut self, cx: &mut Context<Self>) {
        let mode = self.terminal.lock().mode();
        if self.copy_free_type_selection_to_clipboard_if_active(mode, cx) {
            return;
        }

        // Explicit copy actions (terminal.copy, terminal.copyAlternate, and Edit -> Copy)
        // must always copy rather than applying bare Ctrl+C Smart Copy guards or sending 0x03.
        self.copy_current_selection_or_snapshot(cx);
    }

    fn handle_free_type_clipboard_shortcut(
        &mut self,
        shortcut: FreeTypeClipboardShortcut,
        mode: TermMode,
        cx: &mut Context<Self>,
    ) -> bool {
        match shortcut {
            FreeTypeClipboardShortcut::Copy => {
                self.copy_free_type_selection_to_clipboard_if_active(mode, cx)
            }
            FreeTypeClipboardShortcut::Cut => self.cut_free_type_selection_to_clipboard(mode, cx),
            FreeTypeClipboardShortcut::Paste => {
                if !self.free_type_active_command_accepts_clipboard_paste(mode) {
                    return false;
                }
                // Clipboard paste keeps the existing protection and bracketed-paste path.
                self.paste_from_clipboard(cx);
                true
            }
        }
    }

    fn handle_editor_free_type_clipboard_shortcut(
        &mut self,
        shortcut: FreeTypeClipboardShortcut,
        mode: TermMode,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = self.active_editor_integration(mode) else {
            return false;
        };

        match shortcut {
            FreeTypeClipboardShortcut::Copy | FreeTypeClipboardShortcut::Cut => {
                if !editor.capabilities.clipboard || !editor.selection.is_active() {
                    return false;
                }
                let operation = if shortcut == FreeTypeClipboardShortcut::Copy {
                    TerminalEditorClipboardOperation::Copy
                } else {
                    TerminalEditorClipboardOperation::Cut
                };
                let edit_operation = if shortcut == FreeTypeClipboardShortcut::Copy {
                    TerminalEditorEditOperation::Copy
                } else {
                    TerminalEditorEditOperation::Cut
                };
                self.pending_editor_clipboard = Some(PendingTerminalEditorClipboard {
                    application: editor.application,
                    operation,
                    requested_at: std::time::Instant::now(),
                });
                self.send_user_protocol_bytes(
                    editor_operation_bytes(editor.application, edit_operation),
                    cx,
                );
                true
            }
            FreeTypeClipboardShortcut::Paste => {
                if !editor.capabilities.edit {
                    return false;
                }
                let prefix = editor_operation_bytes(
                    editor.application,
                    TerminalEditorEditOperation::PreparePaste,
                );
                self.paste_from_clipboard_after(prefix, cx);
                true
            }
        }
    }

    fn delete_editor_free_type_selection_if_active(
        &mut self,
        mode: TermMode,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(editor) = self.active_editor_integration(mode) else {
            return false;
        };
        if !editor.capabilities.edit || !editor.selection.is_active() {
            return false;
        }
        self.send_user_protocol_bytes(
            editor_operation_bytes(
                editor.application,
                TerminalEditorEditOperation::DeleteSelection,
            ),
            cx,
        );
        true
    }

    fn copy_free_type_selection_to_clipboard_if_active(
        &mut self,
        mode: TermMode,
        cx: &mut Context<Self>,
    ) -> bool {
        if !free_type_mode_allows_command_edit(
            self.settings.free_type_mode,
            mode,
            Modifiers::default(),
        ) {
            return false;
        }
        let Some(selection) = self.selection else {
            return false;
        };
        let input_state = self.input_tracker.state();
        let Some(text) = free_type_selected_command_text(&self.snapshot, selection, &input_state)
        else {
            return false;
        };

        cx.write_to_clipboard(ClipboardItem::new_string(text));
        if !self.settings.keep_selection_on_copy {
            self.set_selection(None);
            cx.notify();
        }
        true
    }

    pub fn cut_to_clipboard(&mut self, cx: &mut Context<Self>) -> bool {
        let mode = self.terminal.lock().mode();
        self.cut_free_type_selection_to_clipboard(mode, cx)
    }

    fn cut_free_type_selection_to_clipboard(
        &mut self,
        mode: TermMode,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.terminal_accepts_input()
            || !free_type_mode_allows_command_edit(
                self.settings.free_type_mode,
                mode,
                Modifiers::default(),
            )
        {
            return false;
        }
        let Some(selection) = self.selection else {
            return false;
        };
        let input_state = self.input_tracker.state();
        let Some((text, bytes)) =
            free_type_selection_cut_payload(&self.snapshot, selection, &input_state, mode)
        else {
            return false;
        };

        // The clipboard receives the exact editable command slice, while the
        // remote line editor remains responsible for applying the deletion.
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        self.set_selection(None);
        self.selecting = false;
        self.selection_autoscroll_position = None;
        self.send_user_protocol_bytes(&bytes, cx);
        true
    }

    fn free_type_active_command_accepts_clipboard_paste(&self, mode: TermMode) -> bool {
        if !self.terminal_accepts_input()
            || !free_type_mode_allows_command_edit(
                self.settings.free_type_mode,
                mode,
                Modifiers::default(),
            )
        {
            return false;
        }
        let input_state = self.input_tracker.state();
        let cursor_row_is_active = self
            .snapshot
            .lines
            .get(self.snapshot.cursor_row)
            .is_some_and(|row| row.active_input);
        cursor_row_is_active
            && input_state.cursor_index <= input_state.value.len()
            && input_state.value.is_char_boundary(input_state.cursor_index)
    }

    fn copy_selection_after_select_if_configured(&mut self, cx: &mut Context<Self>) {
        if !self.settings.copy_on_select || !self.has_selection() {
            return;
        }

        self.copy_on_select_generation = self.copy_on_select_generation.wrapping_add(1);
        let generation = self.copy_on_select_generation;
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let _ = weak.update(cx, |this, cx| {
                if this.copy_on_select_generation != generation || !this.settings.copy_on_select {
                    return;
                }
                let Some(current_text) = this.selected_text().filter(|text| !text.is_empty())
                else {
                    return;
                };
                cx.write_to_clipboard(ClipboardItem::new_string(current_text));
                if !this.settings.keep_selection_on_copy {
                    this.set_selection(None);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn selected_text(&self) -> Option<String> {
        let selection = self.selection?;
        if self.folding_active() && !self.command_folding.select_all {
            let request = Self::selection_request(selection, MAX_CLIPBOARD_EXTRACT_BYTES);
            let hidden = self.command_folding.hidden_selection_lines(
                self.snapshot.scrollback_lines,
                request.start_line,
                request.end_line,
            );
            if !hidden.is_empty() {
                return match self.try_render_session()?.try_extract_visible_selection(
                    &self.snapshot,
                    request,
                    &hidden,
                )? {
                    GridTextExtractResult::Extracted(text) => Some(text),
                    GridTextExtractResult::TooLarge { .. } => None,
                };
            }
        }
        self.text_for_selection(&self.snapshot, selection)
    }

    pub(super) fn select_all(&mut self, cx: &mut Context<Self>) {
        let bounds = self.terminal.lock().retained_grid_bounds();
        // Grid lines are relative to the live screen, even when the viewport is scrolled up.
        let selection = TerminalSelection {
            anchor: TerminalGridPoint {
                line: -(bounds.scrollback_lines as i32),
                col: 0,
            },
            head: TerminalGridPoint {
                line: bounds.rows.saturating_sub(1) as i32,
                col: bounds.cols.saturating_sub(1),
            },
            // Coincident simple endpoints represent a click, not a selected cell.
            mode: if bounds.scrollback_lines == 0 && bounds.rows == 1 && bounds.cols == 1 {
                TerminalSelectionMode::Semantic
            } else {
                TerminalSelectionMode::Simple
            },
        };
        self.selecting = false;
        self.selection_autoscroll_position = None;
        self.copy_on_select_generation = self.copy_on_select_generation.wrapping_add(1);
        self.set_selection(Some(selection));
        self.command_folding.select_all = true;
        cx.notify();
    }

    pub(super) fn copy_all(&mut self, cx: &mut Context<Self>) {
        // A direct copy leaves the user's selection and viewport untouched.
        let request = GridTextExtractRequest::retained(Some(MAX_CLIPBOARD_EXTRACT_BYTES));
        let result = self.terminal.lock().extract_grid_text(request);
        if let GridTextExtractResult::Extracted(text) = result {
            self.copy_on_select_generation = self.copy_on_select_generation.wrapping_add(1);
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn text_for_selection(
        &self,
        viewport: &TerminalSnapshot,
        selection: TerminalSelection,
    ) -> Option<String> {
        if snapshot_request_for_selection(viewport, selection).is_none() {
            return selected_text_for_selection(viewport, selection);
        }
        self.extract_selection(selection, MAX_CLIPBOARD_EXTRACT_BYTES)
    }

    fn extract_selection(&self, selection: TerminalSelection, max_bytes: usize) -> Option<String> {
        Self::extract_selection_from(&self.terminal.lock(), selection, max_bytes)
    }

    fn extract_selection_from(
        terminal: &oxideterm_terminal::TerminalSession,
        selection: TerminalSelection,
        max_bytes: usize,
    ) -> Option<String> {
        match terminal.extract_grid_text(Self::selection_request(selection, max_bytes)) {
            GridTextExtractResult::Extracted(text) => Some(text),
            GridTextExtractResult::TooLarge { .. } => None,
        }
    }

    fn selection_request(selection: TerminalSelection, max_bytes: usize) -> GridTextExtractRequest {
        let (start, end) = selection.normalized();
        GridTextExtractRequest {
            start_line: start.line,
            start_col: start.col,
            end_line: end.line,
            end_col: end.col,
            mode: match selection.mode {
                TerminalSelectionMode::Block => GridTextExtractMode::Block,
                TerminalSelectionMode::Lines => GridTextExtractMode::Lines,
                TerminalSelectionMode::Simple | TerminalSelectionMode::Semantic => {
                    GridTextExtractMode::Simple
                }
            },
            max_bytes: Some(max_bytes),
        }
    }

    pub(super) fn selection_highlight_query(&mut self) -> Option<Arc<Zeroizing<String>>> {
        let selection = self.selection.filter(|selection| !selection.is_empty());
        let Some(selection) =
            selection.filter(|_| self.selection_highlighting_enabled() && !self.selecting)
        else {
            self.selection_highlight_cache = None;
            return None;
        };
        if let Some(cache) = &self.selection_highlight_cache
            && cache.selection == selection
        {
            return cache.query.clone();
        }
        let (start, end) = selection.normalized();
        // Reject ordinary multiline selections before materializing potentially large scrollback.
        let skip_query = start.line.abs_diff(end.line) as usize > MAX_HIGHLIGHT_PATTERN_LENGTH
            || selection.mode == TerminalSelectionMode::Lines
            || (selection.mode == TerminalSelectionMode::Block && start.line != end.line)
            || self.snapshot.lines.iter().enumerate().any(|(row, line)| {
                let grid_line = row as i32 - self.snapshot.display_offset as i32;
                grid_line >= start.line && grid_line < end.line && !line.wrapped
            });
        let query = if skip_query {
            None
        } else {
            Self::extract_selection_from(
                &*self.try_render_session()?,
                selection,
                MAX_HIGHLIGHT_PATTERN_LENGTH * 4,
            )
            .map(Zeroizing::new)
            .filter(|text| text.chars().count() <= MAX_HIGHLIGHT_PATTERN_LENGTH)
            .filter(|text| !text.trim().is_empty() && !text.contains(['\n', '\r']))
            .map(Arc::new)
        };
        // The pane owns this transient text; replacing or disabling it zeroizes the last copy.
        self.selection_highlight_cache = Some(SelectionHighlightCache {
            selection,
            query: query.clone(),
        });
        query
    }

    pub fn selected_text_snapshot(&self) -> Option<String> {
        self.selected_text().filter(|text| !text.is_empty())
    }

    fn free_type_selected_text_candidate(&self) -> Option<String> {
        self.free_type_selected_text_for(None)
    }

    fn free_type_selected_text_for(
        &self,
        session: Option<&oxideterm_terminal::TerminalSession>,
    ) -> Option<String> {
        let selection = self.selection.filter(|selection| !selection.is_empty())?;
        let (start, end) = selection.normalized();
        // Free-type command edits only accept single-line input. Reject multiline
        // and large scrollback selections (e.g. Select All or across folded blocks)
        // before locking the emulator to extract megabytes of retained history.
        if selection.mode == TerminalSelectionMode::Lines
            || (selection.mode == TerminalSelectionMode::Block && start.line != end.line)
            || start.line.abs_diff(end.line) as usize > MAX_FREE_TYPE_SELECTION_ROWS
            || self.snapshot.lines.iter().enumerate().any(|(row, line)| {
                let grid_line = row as i32 - self.snapshot.display_offset as i32;
                grid_line >= start.line && grid_line < end.line && !line.wrapped
            })
        {
            return None;
        }
        let text = if snapshot_request_for_selection(&self.snapshot, selection).is_none() {
            selected_text_for_selection(&self.snapshot, selection)
        } else {
            match session {
                Some(session) => {
                    Self::extract_selection_from(session, selection, MAX_FREE_TYPE_SELECTION_BYTES)
                }
                None => self.extract_selection(selection, MAX_FREE_TYPE_SELECTION_BYTES),
            }
        }?;
        free_type_selected_text_can_be_command_input(&text).then_some(text)
    }

    pub(super) fn copy_selection_to_clipboard_if_present(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(text) = self.selected_text().filter(|text| !text.is_empty()) else {
            return false;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        if !self.settings.keep_selection_on_copy {
            self.set_selection(None);
            cx.notify();
        }
        true
    }

    pub(super) fn copy_redacted_selection_to_clipboard_if_present(
        &mut self,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(text) = self.selected_text().filter(|text| !text.is_empty()) else {
            return false;
        };
        let redacted = oxideterm_gpui_ui::redact_sensitive_text(&text, true, true);
        cx.write_to_clipboard(ClipboardItem::new_string(redacted));
        if !self.settings.keep_selection_on_copy {
            self.set_selection(None);
            cx.notify();
        }
        true
    }

    pub(super) fn terminal_point_for_position(
        &self,
        position: gpui::Point<Pixels>,
    ) -> TerminalPoint {
        let origin = self.content_origin();
        let (painted, smooth_scroll_y_offset) = self.painted_viewport();
        let row = terminal_viewport_row_for_position(
            f32::from(position.y - origin.y),
            smooth_scroll_y_offset,
            self.metrics.line_height_f32(),
            if self.long_line_view_active() {
                self.snapshot.rows
            } else {
                painted.lines.len()
            },
        );
        let offset = if self.logical_viewport().is_some()
            && painted.lines.get(row).is_some_and(|line| line.active_input)
        {
            self.pinned_horizontal_offset()
        } else {
            self.output_slice_offset()
        };
        let col = ((f32::from(position.x - origin.x) - self.terminal_content_padding_x()
            + f32::from(offset))
            / self.metrics.cell_width_f32())
        .floor()
        .max(0.0) as usize;
        let col = col / painted.lines.get(row).map_or(1, |r| r.hints.column_scale());
        let logical_col = painted
            .lines
            .get(row)
            .filter(|_| self.settings.bidi_enabled)
            .and_then(visual_line_for_row_if_bidi)
            .map(|line| line.logical_col_for_visual_col(col))
            .unwrap_or(col);

        TerminalPoint {
            row,
            col: logical_col.min(if self.logical_viewport().is_some() {
                self.snapshot.cols + 1
            } else {
                self.snapshot.cols.saturating_sub(1)
            }),
        }
    }

    fn report_point(&self, position: gpui::Point<Pixels>, mode: TermMode) -> TerminalPoint {
        if !mode.contains(TermMode::PIXEL_MOUSE) {
            return self.tmux_local_point(self.terminal_point_for_position(position));
        }
        let local = position - self.content_origin();
        let cw = self.metrics.cell_width_f32();
        let ch = self.metrics.line_height_f32();
        let mut x = f32::from(local.x) - self.terminal_content_padding_x();
        let mut y =
            f32::from(local.y) - TERMINAL_CONTENT_PADDING - f32::from(self.smooth_scroll_offset_px);
        if self.is_tmux_control_mode() {
            let global = TerminalPoint {
                col: (x / cw) as usize,
                row: (y / ch) as usize,
            };
            let pane = self.tmux_local_point(global);
            x -= global.col.saturating_sub(pane.col) as f32 * cw;
            y -= global.row.saturating_sub(pane.row) as f32 * ch;
        }
        oxideterm_gpui_terminal_view::input::pixel_mouse_point(
            x,
            y,
            self.viewport_scale_factor_bits.map_or(1., f32::from_bits),
            cw * self.snapshot.cols as f32,
            ch * self.snapshot.rows as f32,
        )
    }

    fn tmux_local_point(&self, point: TerminalPoint) -> TerminalPoint {
        let (col, row) = self.terminal.lock().tmux_local_point(point.col, point.row);
        TerminalPoint { row, col }
    }

    pub(super) fn link_at_position(
        &self,
        position: gpui::Point<Pixels>,
    ) -> Option<TerminalLinkRange> {
        if self.command_gutter_contains(position) {
            return None;
        }
        let point = self.terminal_point_for_position(position);
        let cell = self
            .painted_viewport()
            .0
            .lines
            .get(point.row)
            .and_then(|row| row.cells.get(point.col))?;

        if cell.hyperlink().is_none() && !is_link_interactive_cell(cell) {
            return None;
        }
        self.layout_cache.borrow_mut().link_at(
            self.painted_viewport().0,
            point.row,
            point.col,
            self.settings
                .detect_file_paths_as_links
                .then_some(oxideterm_environment::archive::is_archive_path),
        )
    }

    fn show_scrollbar(&mut self, cx: &mut Context<Self>) {
        let was_visible = self.scrollbar_visible;
        self.scrollbar_visible = true;
        self.scrollbar_hide_deadline = Some(cx.background_executor().now() + SCROLLBAR_HIDE_DELAY);
        if self.scrollbar_hide_task.is_none() {
            // Reuse one timer task across high-frequency scroll events instead of
            // spawning and cancelling a task on every trackpad tick.
            self.scrollbar_hide_task = Some(cx.spawn(async move |pane, cx| {
                loop {
                    let now = cx.background_executor().now();
                    let Ok(remaining) = pane.read_with(cx, |pane, _| {
                        pane.scrollbar_hide_deadline
                            .map(|deadline| deadline.saturating_duration_since(now))
                    }) else {
                        break;
                    };
                    let Some(remaining) = remaining else {
                        break;
                    };
                    if !remaining.is_zero() {
                        cx.background_executor().timer(remaining).await;
                        continue;
                    }
                    let Ok(finished) = pane.update(cx, |pane, cx| {
                        let now = cx.background_executor().now();
                        if pane
                            .scrollbar_hide_deadline
                            .is_some_and(|deadline| now < deadline)
                        {
                            return false;
                        }
                        pane.scrollbar_hide_deadline = None;
                        pane.scrollbar_hide_task = None;
                        if pane.scrollbar_drag.is_none() && !pane.scrollbar_hovered {
                            pane.scrollbar_visible = false;
                            cx.notify();
                        }
                        true
                    }) else {
                        break;
                    };
                    if finished {
                        break;
                    }
                }
            }));
        }
        if !was_visible {
            cx.notify();
        }
    }

    pub(super) fn set_scrollbar_hovered(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if self.scrollbar_hovered == hovered {
            return;
        }
        self.scrollbar_hovered = hovered;
        if hovered {
            self.scrollbar_visible = true;
            self.scrollbar_hide_deadline = None;
            self.scrollbar_hide_task = None;
            self.clear_terminal_hover(cx);
            self.hovered_link = None;
            self.hovered_privacy_cell = None;
            self.hovered_command_mark_id = None;
            cx.notify();
        } else {
            self.show_scrollbar(cx);
        }
    }

    fn scrollbar_geometry(&self) -> Option<ScrollbarGeometry> {
        self.long_line_scrollbar()
            .or_else(|| {
                terminal_scrollbar_for_viewport_display_offset(
                    self.displayed_snapshot(),
                    &self.metrics,
                    self.snapshot.rows,
                    self.smooth_scroll_display_offset(),
                )
            })
            .map(|scrollbar| {
                let origin = self.content_origin();
                let viewport_width = self
                    .bounds
                    .map(|bounds| bounds.size.width)
                    .unwrap_or_else(|| px(0.0));
                let x = terminal_scrollbar_x_for_viewport(viewport_width);
                ScrollbarGeometry {
                    x: origin.x + x,
                    y: origin.y + px(TERMINAL_CONTENT_PADDING),
                    top: px(scrollbar.top),
                    height: px(scrollbar.height),
                    track_height: px(self.snapshot.rows as f32 * self.metrics.line_height_f32()),
                }
            })
    }

    fn horizontal_scrollbar_geometry(&self) -> Option<HorizontalScrollbarGeometry> {
        let bounds = self.bounds?;
        let max_scroll = self.terminal_horizontal_scroll_limit();
        let gutter_width = self.timestamp_gutter_width() + self.command_mark_gutter_width();
        let track_width = (bounds.size.width - px(gutter_width)).max(px(0.0));
        let scrollbar = terminal_horizontal_scrollbar_for_viewport(
            f32::from(track_width),
            f32::from(max_scroll),
            f32::from(self.horizontal_scroll_offset_px),
        )?;
        Some(HorizontalScrollbarGeometry {
            x: bounds.origin.x + px(gutter_width),
            y: bounds.origin.y + bounds.size.height - px(SCROLLBAR_WIDTH),
            left: px(scrollbar.left),
            width: px(scrollbar.width),
            track_width,
            max_scroll: px(scrollbar.max_scroll),
        })
    }

    fn set_horizontal_scrollbar_position(
        &mut self,
        position: gpui::Point<Pixels>,
        thumb_offset_x: Pixels,
        cx: &mut Context<Self>,
    ) {
        let Some(geometry) = self.horizontal_scrollbar_geometry() else {
            return;
        };
        let thumb_travel = (geometry.track_width - geometry.width).max(px(1.0));
        let thumb_left = (position.x - geometry.x - thumb_offset_x).clamp(px(0.0), thumb_travel);
        let next_offset = thumb_left / thumb_travel * geometry.max_scroll;
        if next_offset != self.horizontal_scroll_offset_px {
            self.set_horizontal_offset(next_offset);
            cx.notify();
        }
    }

    fn set_scrollbar_position(
        &mut self,
        position: gpui::Point<Pixels>,
        thumb_offset_y: Pixels,
        cx: &mut Context<Self>,
    ) {
        let Some(geometry) = self.scrollbar_geometry() else {
            return;
        };

        self.cancel_search_reveal();
        self.search_navigation_needs_viewport_anchor = true;

        let available = (geometry.track_height - geometry.height).max(px(1.0));
        let y = (position.y - geometry.y - thumb_offset_y).clamp(px(0.0), available);
        let scroll_fraction = y / available;
        if self.drag_long_lines(scroll_fraction) {
            cx.notify();
            return;
        }
        let history = self.visible_scroll_history();
        let offset = ((1.0 - scroll_fraction) * history as f32).round() as usize;
        if self.folding_active() {
            self.clear_smooth_scroll_remainder();
            self.scroll_fold_to_offset(offset);
            cx.notify();
            return;
        }
        let snapshot = {
            let mut terminal = self.terminal.lock();
            terminal.scroll_to_display_offset(offset);
            terminal.snapshot_consuming_damage()
        };
        self.clear_smooth_scroll_remainder();
        self.snapshot = self.stamp_snapshot(snapshot);
        cx.notify();
    }

    fn start_selection(
        &mut self,
        position: gpui::Point<Pixels>,
        mode: TerminalSelectionMode,
        cx: &mut Context<Self>,
    ) {
        let point = self.terminal_point_for_position(position);
        let Some(point) = self.physical_grid_point(point) else {
            return;
        };
        self.set_selection(Some(TerminalSelection {
            anchor: point,
            head: point,
            mode,
        }));
        self.selecting = true;
        self.selection_autoscroll_position = Some(position);
        self.schedule_selection_autoscroll(cx);
        cx.notify();
    }

    fn select_word(&mut self, position: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let point = self.terminal_point_for_position(position);
        if let Some(selection) = word_selection_at_point(self.painted_viewport().0, point) {
            let selection = self.physical_selection(selection);
            self.set_selection(Some(selection));
            self.selecting = false;
            cx.notify();
        } else {
            self.start_selection(position, TerminalSelectionMode::Simple, cx);
        }
    }

    fn select_matching_pair(
        &mut self,
        position: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let point = self.terminal_point_for_position(position);
        let Some(selection) = matching_pair_selection_at_point(self.painted_viewport().0, point)
        else {
            return false;
        };
        let selection = self.physical_selection(selection);
        self.set_selection(Some(selection));
        self.selecting = false;
        cx.notify();
        true
    }

    fn select_line(&mut self, position: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let point = self.terminal_point_for_position(position);
        if let Some(selection) = line_selection_at_point(self.painted_viewport().0, point) {
            let selection = self.physical_selection(selection);
            self.set_selection(Some(selection));
            self.selecting = false;
            cx.notify();
        } else {
            self.start_selection(position, TerminalSelectionMode::Simple, cx);
        }
    }

    fn update_selection(&mut self, position: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        if !self.selecting {
            return;
        }

        let point = self.terminal_point_for_position(position);
        let point = self.physical_grid_point(point);
        if let Some(selection) = &mut self.selection {
            if let Some(point) = point {
                selection.head = point;
            }
        }
        self.set_selection(self.selection);
        cx.notify();
    }

    fn finish_selection(&mut self, position: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        self.update_selection(position, cx);
        self.selecting = false;
        self.selection_autoscroll_position = None;
        self.copy_selection_after_select_if_configured(cx);
    }

    fn update_selection_with_autoscroll(
        &mut self,
        position: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.selection_autoscroll_position = Some(position);
        self.update_selection(position, cx);
        self.schedule_selection_autoscroll(cx);
    }

    fn schedule_selection_autoscroll(&mut self, cx: &mut Context<Self>) {
        if self.selection_autoscroll_scheduled {
            return;
        }
        // Browser terminals keep extending a drag selection after the pointer
        // leaves the viewport; GPUI needs an explicit scroll tick for that.
        self.selection_autoscroll_scheduled = true;
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(
                    TERMINAL_SELECTION_AUTOSCROLL_INTERVAL_MS,
                ))
                .await;
            let _ = weak.update(cx, |this, cx| {
                this.selection_autoscroll_scheduled = false;
                this.run_selection_autoscroll_tick(cx);
            });
        })
        .detach();
    }

    fn run_selection_autoscroll_tick(&mut self, cx: &mut Context<Self>) {
        let Some(position) = self.selection_autoscroll_position else {
            return;
        };
        if !self.selecting {
            self.selection_autoscroll_position = None;
            return;
        }

        let delta_rows = self.selection_autoscroll_delta_rows(position);
        if delta_rows == 0 {
            return;
        }

        if let Some(view) = self.logical_viewport() {
            let previous = view.physical_top_line;
            self.cancel_search_reveal();
            self.search_navigation_needs_viewport_anchor = true;
            self.move_logical_rows(-delta_rows);
            if self
                .logical_viewport()
                .is_some_and(|v| v.physical_top_line != previous)
            {
                self.update_selection(position, cx);
                self.schedule_selection_autoscroll(cx);
            }
            return;
        }
        let current_offset = self.visible_scroll_offset();
        let target_offset = if delta_rows > 0 {
            current_offset.saturating_add(delta_rows as usize)
        } else {
            current_offset.saturating_sub(delta_rows.unsigned_abs() as usize)
        }
        .min(self.visible_scroll_history());

        if target_offset == current_offset {
            return;
        }

        self.cancel_search_reveal();
        self.search_navigation_needs_viewport_anchor = true;

        self.clear_smooth_scroll_remainder();
        if self.folding_active() {
            self.scroll_fold_to_offset(target_offset);
        } else {
            let snapshot = {
                let mut terminal = self.terminal.lock();
                terminal.scroll_to_display_offset(target_offset);
                terminal.snapshot_consuming_damage()
            };
            self.snapshot = self.stamp_snapshot(snapshot);
        }
        self.update_selection(position, cx);
        self.schedule_selection_autoscroll(cx);
    }

    fn selection_autoscroll_delta_rows(&self, position: gpui::Point<Pixels>) -> i32 {
        let origin = self.content_origin();
        let top = origin.y + px(TERMINAL_CONTENT_PADDING);
        let bottom = top + px(self.snapshot.rows.max(1) as f32 * self.metrics.line_height_f32());
        terminal_selection_autoscroll_delta_rows(position.y, top, bottom, self.metrics.line_height)
    }

    fn apply_scroll_action(&mut self, action: TerminalScrollAction, cx: &mut Context<Self>) {
        self.show_scrollbar(cx);
        self.cancel_search_reveal();
        self.search_navigation_needs_viewport_anchor = true;
        if self.long_line_view_active() {
            self.clear_smooth_scroll_remainder();
            let page = self.snapshot.rows.saturating_sub(1).max(1) as i32;
            match action {
                TerminalScrollAction::PageUp => self.move_logical_rows(-page),
                TerminalScrollAction::PageDown => self.move_logical_rows(page),
                TerminalScrollAction::LineUp => self.move_logical_rows(-1),
                TerminalScrollAction::LineDown => self.move_logical_rows(1),
                TerminalScrollAction::Top => {
                    self.seek_long_lines(Some(-(self.snapshot.scrollback_lines as i32)), 0)
                }
                TerminalScrollAction::Bottom => self.seek_long_lines(None, 0),
            }
            cx.notify();
            return;
        }
        if self.folding_active() {
            let current = self
                .pending_fold_offset()
                .unwrap_or_else(|| self.visible_scroll_offset());
            let page = self.snapshot.rows.saturating_sub(1).max(1);
            let target = match action {
                TerminalScrollAction::PageUp => current.saturating_add(page),
                TerminalScrollAction::PageDown => current.saturating_sub(page),
                TerminalScrollAction::LineUp => current.saturating_add(1),
                TerminalScrollAction::LineDown => current.saturating_sub(1),
                TerminalScrollAction::Top => self.visible_scroll_history(),
                TerminalScrollAction::Bottom => 0,
            };
            self.clear_smooth_scroll_remainder();
            self.scroll_fold_to_offset(target.min(self.visible_scroll_history()));
            cx.notify();
            return;
        }
        let snapshot = {
            let mut terminal = self.terminal.lock();
            match action {
                TerminalScrollAction::PageUp => terminal.page_up(),
                TerminalScrollAction::PageDown => terminal.page_down(),
                TerminalScrollAction::LineUp => terminal.scroll_lines(1),
                TerminalScrollAction::LineDown => terminal.scroll_lines(-1),
                TerminalScrollAction::Top => terminal.scroll_to_top(),
                TerminalScrollAction::Bottom => terminal.scroll_to_bottom(),
            }
            terminal.snapshot_consuming_damage()
        };
        self.clear_smooth_scroll_remainder();
        self.snapshot = self.stamp_snapshot(snapshot);
        cx.notify();
    }

    pub(super) fn select_next_search_match(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.cancel_search_reveal();
        let matches = self.current_search_matches();
        if matches.is_empty() {
            self.selected_search_match = None;
            cx.notify();
            return;
        }

        let current = self
            .selected_search_match
            .unwrap_or(0)
            .min(matches.len() - 1);
        // Use the same frame for the folded anchor and the matching ranges.
        if !self.folding_active() {
            let snapshot = self.terminal.lock().snapshot_consuming_damage();
            self.snapshot = self.stamp_snapshot(snapshot);
        }
        self.selected_search_match =
            if std::mem::take(&mut self.search_navigation_needs_viewport_anchor) {
                self.nearest_search_match(&matches)
            } else {
                Some(if forward {
                    (current + 1) % matches.len()
                } else if current == 0 {
                    matches.len() - 1
                } else {
                    current - 1
                })
            };
        let selected = matches[self.selected_search_match.unwrap()].clone();
        self.scroll_to_search_match(&selected, cx);
    }

    pub(super) fn nearest_search_match(&self, matches: &[TerminalSearchMatch]) -> Option<usize> {
        let (top, bottom) = if let Some(view) = self.logical_viewport() {
            (
                i64::from(view.physical_top_line),
                i64::from(view.physical_bottom_line),
            )
        } else {
            let frame = self.painted_viewport().0;
            let first = frame.scrollback_lines.saturating_sub(frame.display_offset);
            let origin = self.snapshot.scrollback_lines as i64;
            // Map the exclusive end so a summary on the last row covers its entire output.
            let end = first + frame.rows.min(frame.lines.len());
            (
                self.command_folding.physical_line(first) as i64 - origin,
                self.command_folding.physical_line(end) as i64 - origin - 1,
            )
        };
        // Resolved matches are ordered and non-overlapping. Only the last row
        // above the viewport and the first match reaching past it can win.
        let end = |hit: &TerminalSearchMatch| {
            i64::from(hit.ranges.last().map_or(hit.line, |range| range.line))
        };
        let next = matches.partition_point(|hit| end(hit) < top);
        if next == 0 {
            return (!matches.is_empty()).then_some(0);
        }
        let previous_end = end(&matches[next - 1]);
        if let Some(hit) = matches.get(next)
            && i64::from(hit.line) - bottom < top - previous_end
        {
            return Some(next);
        }
        // Buffer order breaks ties, including multiple matches on one row.
        Some(matches[..next].partition_point(|hit| end(hit) < previous_end))
    }

    pub(super) fn scroll_to_selected_search_match(&mut self, cx: &mut Context<Self>) {
        let matches = self.current_search_matches();
        let Some(index) = self
            .selected_search_match
            .filter(|index| *index < matches.len())
        else {
            return;
        };
        let selected = matches[index].clone();
        self.scroll_to_search_match(&selected, cx);
    }

    fn scroll_to_search_match(
        &mut self,
        search_match: &TerminalSearchMatch,
        cx: &mut Context<Self>,
    ) {
        if self.long_line_view_active() {
            self.reveal_long_line_match(search_match);
            cx.notify();
            return;
        }
        if self.command_grid_pending() || self.command_folding.deferred {
            // A physical line from the retained frame cannot be replayed after reflow.
            self.pending_search_reveal = Some(SearchReveal::Selected);
            cx.notify();
        } else if self.folding_active() {
            self.clear_smooth_scroll_remainder();
            self.request_fold_search(search_match);
            cx.notify();
        } else {
            let line = (self.snapshot.scrollback_lines as i64 + i64::from(search_match.line)).max(0)
                as usize;
            self.scroll_to_absolute_line(line, cx);
        }
    }

    pub(crate) fn handle_mouse_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.clear_terminal_hover(cx);
        if self.tmux_selection_pending {
            self.pending_tmux_mouse
                .push_back(DeferredTmuxMouse::Down(event.clone()));
            return;
        }
        if self.context_menu.is_some() {
            self.dismiss_terminal_context_menu(cx);
        }

        match event.button {
            MouseButton::Left => self.left_mouse_gesture = None,
            MouseButton::Right => {
                self.tracked_right_application_modifiers = None;
                self.mouse_paste_button = None;
            }
            _ => {}
        }

        if event.button == MouseButton::Left
            && let Some(geometry) = self.horizontal_scrollbar_geometry()
            && geometry.contains_track(event.position)
        {
            let thumb_offset_x = if geometry.contains_thumb(event.position) {
                event.position.x - geometry.x - geometry.left
            } else {
                geometry.width / 2.0
            };
            self.horizontal_scrollbar_drag = Some(HorizontalScrollbarDrag { thumb_offset_x });
            self.set_horizontal_scrollbar_position(event.position, thumb_offset_x, cx);
            return;
        }

        if event.button == MouseButton::Left && self.command_gutter_contains(event.position) {
            self.set_selection(None);
            self.selecting = false;
            self.selection_autoscroll_position = None;
            self.set_selected_command_mark(
                self.command_at_position(event.position).map(str::to_owned),
            );
            cx.notify();
            return;
        }

        if event.button == MouseButton::Left
            && self.scrollbar_visible
            && let Some(geometry) = self.scrollbar_geometry()
            && geometry.contains_thumb(event.position)
        {
            let thumb_offset_y = event.position.y - geometry.y - geometry.top;
            self.scrollbar_drag = Some(ScrollbarDrag { thumb_offset_y });
            self.begin_long_line_drag();
            self.set_scrollbar_position(event.position, thumb_offset_y, cx);
            return;
        }

        let application_override = event.button == MouseButton::Left
            && self.terminal_first()
            && event.modifiers.alt
            && mouse_mode(self.terminal.lock().mode(), event.modifiers.shift);
        if event.button == MouseButton::Left
            && !application_override
            && terminal_link_activation_allowed(
                event.modifiers,
                self.settings.open_links_with_modifier,
            )
            && self.activate_interactive_trigger(event, cx)
        {
            return;
        }

        if event.button == MouseButton::Left
            && !application_override
            && terminal_link_activation_allowed(
                event.modifiers,
                self.settings.open_links_with_modifier,
            )
            && let Some(link) = self.link_at_position(event.position)
        {
            self.activate_terminal_link(&link, cx);
            return;
        }

        // Extending a scrollback anchor must skip tmux hit testing, which can replace it.
        let single_left = event.button == MouseButton::Left && event.click_count <= 1;
        let extend_selection = single_left && event.modifiers.shift && self.selection.is_some();
        if single_left && !extend_selection {
            let point = self.terminal_point_for_position(event.position);
            let separator = self.terminal.lock().tmux_separator_at(point.col, point.row);
            if let Some(separator) = separator {
                self.tmux_separator_drag = Some(TmuxSeparatorDrag {
                    separator,
                    last_point: point,
                });
                self.set_selection(None);
                self.selecting = false;
                cx.notify();
                return;
            }
        }

        let mut selected_tmux_pane = false;
        if single_left && !extend_selection {
            let point = self.terminal_point_for_position(event.position);
            let selection = match self.completed_tmux_selection.take() {
                Some(selected) => Ok(Some(selected)),
                None => self
                    .terminal
                    .lock()
                    .begin_tmux_pane_selection(point.col, point.row),
            };
            let selected_snapshot = match selection {
                Ok(None) => {
                    self.tmux_selection_pending = true;
                    self.pending_tmux_mouse
                        .push_back(DeferredTmuxMouse::Down(event.clone()));
                    return;
                }
                Ok(Some(true)) => Some(self.terminal.lock().snapshot_consuming_damage()),
                _ => None,
            };
            if let Some(snapshot) = selected_snapshot {
                self.set_selection(None);
                self.snapshot = self.stamp_snapshot(snapshot);
                selected_tmux_pane = true;
                cx.notify();
            }
        }

        let mode = self.terminal.lock().mode();
        if (event.button == MouseButton::Middle && self.settings.middle_click_paste)
            || (event.button == MouseButton::Right
                && self.right_click_paste_requested(mode, event.modifiers))
        {
            // Keep the entire gesture local, including release after modifier changes.
            self.mouse_paste_button = Some(event.button);
            self.last_mouse_report_point = None;
            return;
        }

        if self.start_free_type_drag_candidate(event, mode) {
            cx.notify();
            return;
        }

        let modifiers = match event.button {
            MouseButton::Right => {
                let Some(modifiers) = self.right_application_modifiers(mode, event.modifiers)
                else {
                    self.open_terminal_context_menu(event, cx);
                    return;
                };
                self.tracked_right_application_modifiers = Some(modifiers);
                Some(modifiers)
            }
            MouseButton::Left if self.terminal_first() => {
                application_override.then_some(Modifiers {
                    alt: false,
                    ..event.modifiers
                })
            }
            _ => mouse_mode(mode, event.modifiers.shift).then_some(event.modifiers),
        };
        if selected_tmux_pane && modifiers.is_none() {
            return;
        }

        if let Some(modifiers) = modifiers {
            if event.button == MouseButton::Left {
                self.left_mouse_gesture = Some(LeftMouseGesture::Application { modifiers });
            }
            let point = self.report_point(event.position, mode);
            self.last_mouse_report_point = Some(point);
            if let Some(report) = mouse_button_report(point, event.button, modifiers, true, mode) {
                self.send_protocol_bytes(&report, cx);
            }
        } else if self.selection_allowed(event.modifiers.shift) {
            if self.command_folding.deferred
                || (self.folding_active() && self.command_grid_pending())
            {
                return;
            }
            if event.button == MouseButton::Left {
                self.left_mouse_gesture = Some(LeftMouseGesture::LocalSelection);
            }
            if extend_selection {
                self.selecting = true;
                self.update_selection_with_autoscroll(event.position, cx);
                return;
            }
            match event.click_count {
                0 | 1 => self.start_selection(
                    event.position,
                    if event.modifiers.alt {
                        TerminalSelectionMode::Block
                    } else {
                        TerminalSelectionMode::Simple
                    },
                    cx,
                ),
                2 => {
                    let matching_pair_selected = free_type_mode_allows_command_edit(
                        self.settings.free_type_mode,
                        mode,
                        event.modifiers,
                    ) && self.select_matching_pair(event.position, cx);
                    if !matching_pair_selected {
                        self.select_word(event.position, cx);
                    }
                }
                _ => self.select_line(event.position, cx),
            }
        } else {
            self.selecting = false;
            self.selection_autoscroll_position = None;
            self.set_selection(None);
        }
    }

    fn is_link_openable(link: &TerminalLinkRange) -> bool {
        match link.kind {
            TerminalLinkKind::Url => true,
            TerminalLinkKind::Path => {
                let path = link.target.trim_matches(['\'', '"', '`']);
                oxideterm_environment::archive::is_archive_path(path)
                    || env::current_dir()
                        .ok()
                        .and_then(|base_dir| path_link_to_file_url(&link.target, &base_dir))
                        .is_some()
            }
            TerminalLinkKind::Trigger => false,
        }
    }

    pub(super) fn activate_terminal_link(
        &mut self,
        link: &TerminalLinkRange,
        cx: &mut Context<Self>,
    ) {
        match link.kind {
            TerminalLinkKind::Url => cx.open_url(&link.target),
            TerminalLinkKind::Trigger => {}
            TerminalLinkKind::Path => {
                let path = link.target.trim_matches(['\'', '"', '`']);
                if oxideterm_environment::archive::is_archive_path(path) {
                    self.archive_path_requested = Some(Zeroizing::new(path.to_string()));
                    self.context_action_requested =
                        Some(TerminalContextAction::PreviewArchiveCommand);
                    cx.emit(TerminalPaneEvent::ContextActionRequested);
                    return;
                }
                if let Ok(base_dir) = env::current_dir()
                    && let Some(url) = path_link_to_file_url(&link.target, &base_dir)
                {
                    cx.open_url(&url);
                }
            }
        }
    }

    pub(crate) fn open_terminal_context_menu(
        &mut self,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        let Some(bounds) = self.bounds else {
            return;
        };

        let link = self
            .link_at_position(event.position)
            .filter(Self::is_link_openable);
        let reference_line = self.absolute_line_for_position(event.position);
        let terminal_mode = self.terminal.lock().mode();
        let command_mark_ui_visible = self.command_actions_available(terminal_mode);
        let command_mark_id = command_mark_ui_visible
            .then(|| self.command_mark_id_at_absolute_line(reference_line))
            .flatten();
        let navigation_line =
            self.context_menu_navigation_line(reference_line, command_mark_id.as_deref());

        // The Tauri/Web terminal now owns a copy/paste context menu instead of
        // exposing the WebView menu. Store pane-local coordinates so the GPUI
        // overlay tracks the same terminal surface without affecting TUI mouse mode.
        self.context_menu_presence.reopen();
        self.context_menu = Some(TerminalContextMenu {
            x: f32::from(event.position.x - bounds.origin.x),
            y: f32::from(event.position.y - bounds.origin.y),
            command_copy: false,
            serial_transfer_menu: false,
            encoding_menu: false,
            trigger: None,
            link,
            target: self.terminal_point_for_position(event.position),
            has_selection: self.has_selection(),
            reference_line: navigation_line,
            command_mark_id,
            has_previous_command: command_mark_ui_visible
                && self
                    .previous_command_mark_id_before_line(navigation_line)
                    .is_some(),
            has_next_command: command_mark_ui_visible
                && self
                    .next_command_mark_id_after_line(navigation_line)
                    .is_some(),
            active_submenu: None,
        });
        self.selecting = false;
        cx.notify();
    }

    fn terminal_first(&self) -> bool {
        !self.settings.application_mouse_first && !self.settings.selection_requires_shift
    }

    fn right_application_modifiers(
        &self,
        mode: TermMode,
        modifiers: Modifiers,
    ) -> Option<Modifiers> {
        if !mouse_mode(mode, modifiers.shift) {
            return None;
        }
        if self.terminal_first() && self.has_selection() {
            // Alt bypasses the selection menu without changing the application's command.
            return modifiers.alt.then_some(Modifiers {
                alt: false,
                ..modifiers
            });
        }
        Some(modifiers)
    }

    pub(super) fn handle_mouse_up_out(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if self.tmux_selection_pending {
            self.pending_tmux_mouse
                .push_back(DeferredTmuxMouse::UpOut(event.clone()));
            return;
        }
        if (event.button == MouseButton::Left && self.left_mouse_gesture.is_some())
            || (event.button == MouseButton::Right
                && self.tracked_right_application_modifiers.is_some())
        {
            self.finish_mouse_gesture(event, true, cx);
        }
    }

    pub(crate) fn handle_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        // Releasing the left button outside the window never delivers `mouse_up`,
        // so the drag autoscroll keeps running. When the pointer comes back with
        // the button already released, finish the drag here.
        if event.pressed_button.is_none() {
            if self.left_mouse_gesture.take().is_some()
                || self.tracked_right_application_modifiers.is_some()
            {
                self.last_mouse_report_point = None;
            }
            self.tracked_right_application_modifiers = None;
        }
        if event.pressed_button.is_none() && self.selecting {
            self.selecting = false;
            self.selection_autoscroll_position = None;
            cx.notify();
        }
        let hovered = event.pressed_button.is_none()
            && !self.selecting
            && self.context_menu.is_none()
            && self
                .scrollbar_geometry()
                .is_some_and(|geometry| geometry.contains_thumb(event.position));
        self.set_scrollbar_hovered(hovered, cx);
        if hovered {
            return;
        }
        if self.tmux_selection_pending {
            self.pending_tmux_mouse
                .push_back(DeferredTmuxMouse::Move(event.clone()));
            return;
        }
        if let Some(button) = self.mouse_paste_button {
            if event.pressed_button == Some(button) {
                return;
            }
            self.mouse_paste_button = None;
        }
        if let Some(drag) = self.horizontal_scrollbar_drag
            && event.pressed_button == Some(MouseButton::Left)
        {
            self.set_horizontal_scrollbar_position(event.position, drag.thumb_offset_x, cx);
            return;
        }

        if let Some(drag) = self.tmux_separator_drag
            && event.pressed_button == Some(MouseButton::Left)
        {
            let point = self.terminal_point_for_position(event.position);
            let delta = match drag.separator.direction {
                TmuxSeparatorDirection::LeftRight => point.col as i64 - drag.last_point.col as i64,
                TmuxSeparatorDirection::TopBottom => point.row as i64 - drag.last_point.row as i64,
            };
            let delta = delta.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
            if delta != 0
                && self
                    .terminal
                    .lock()
                    .resize_tmux_separator(drag.separator, delta)
                    .unwrap_or(false)
            {
                self.tmux_separator_drag = Some(TmuxSeparatorDrag {
                    last_point: point,
                    ..drag
                });
                self.snapshot_dirty = true;
                cx.notify();
            }
            return;
        }

        let mode = self.terminal.lock().mode();
        let can_hover_terminal_content = !self.selecting
            && self.scrollbar_drag.is_none()
            && self.horizontal_scrollbar_drag.is_none()
            && !mouse_mode(mode, event.modifiers.shift);
        let mut hovered_link = can_hover_terminal_content
            .then(|| self.link_at_position(event.position))
            .flatten();
        if can_hover_terminal_content
            && event.pressed_button.is_none()
            && self.context_menu.is_none()
            && !self.snapshot_dirty
        {
            if let Some(link) = hovered_link.as_ref() {
                if link.kind == TerminalLinkKind::Path
                    && oxideterm_environment::archive::is_archive_path(
                        link.target.trim_matches(['\'', '"', '`']),
                    )
                {
                    self.update_archive_hover(link, event.position, cx);
                } else if link.explicit {
                    self.update_hyperlink_hover(link, event.position, cx);
                } else {
                    self.clear_terminal_hover(cx);
                }
            } else if self.update_interactive_trigger_hover(event.position, cx) {
                hovered_link = self
                    .interactive_trigger_hover
                    .as_ref()
                    .and_then(|hover| hover.link.clone());
            } else if self.preferences.timestamp_hover {
                self.update_timestamp_hover(event.position, cx);
            } else {
                self.clear_terminal_hover(cx);
            }
        } else {
            self.clear_terminal_hover(cx);
        }
        let can_hover_command_marks =
            can_hover_terminal_content && self.command_actions_available(mode);
        let hovered_command_mark_id = can_hover_command_marks
            .then(|| self.command_at_position(event.position))
            .flatten();
        let mark_changed = hovered_command_mark_id != self.hovered_command_mark_id.as_deref();
        if mark_changed {
            self.hovered_command_mark_id = hovered_command_mark_id.map(str::to_owned);
        }
        let hovered_privacy_cell = if can_hover_terminal_content
            && oxideterm_gpui_ui::privacy_terminal_redaction().is_active()
        {
            let point = self.terminal_point_for_position(event.position);
            Some((point.row, point.col))
        } else {
            None
        };
        let privacy_peek_changed = hovered_privacy_cell != self.hovered_privacy_cell;
        if privacy_peek_changed {
            self.hovered_privacy_cell = hovered_privacy_cell;
        }
        if mark_changed || hovered_link != self.hovered_link || privacy_peek_changed {
            self.hovered_link = hovered_link;
            cx.notify();
        }

        if let Some(drag) = self.scrollbar_drag
            && event.pressed_button == Some(MouseButton::Left)
        {
            self.set_scrollbar_position(event.position, drag.thumb_offset_y, cx);
            return;
        }

        if self.update_free_type_drag(event, cx) {
            return;
        }

        let modifiers = match event.pressed_button {
            Some(MouseButton::Left) => match self.left_mouse_gesture {
                Some(LeftMouseGesture::Application { modifiers }) => Some(modifiers),
                Some(LeftMouseGesture::LocalSelection) => {
                    self.update_selection_with_autoscroll(event.position, cx);
                    return;
                }
                None => None,
            },
            Some(MouseButton::Right) => self.tracked_right_application_modifiers,
            _ => mouse_mode(mode, event.modifiers.shift).then_some(event.modifiers),
        };
        if let Some(modifiers) = modifiers
            && mouse_tracking_active(mode)
        {
            if self.command_gutter_contains(event.position) {
                return;
            }
            let point = self.report_point(event.position, mode);
            if self.last_mouse_report_point == Some(point) {
                return;
            }
            self.last_mouse_report_point = Some(point);
            if let Some(report) = mouse_moved_report(point, event.pressed_button, modifiers, mode) {
                self.send_protocol_bytes(&report, cx);
            }
        }
    }

    pub(crate) fn handle_mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if self.tmux_selection_pending {
            self.pending_tmux_mouse
                .push_back(DeferredTmuxMouse::Up(event.clone()));
            return;
        }
        if self.horizontal_scrollbar_drag.take().is_some() {
            cx.notify();
            return;
        }

        if self.tmux_separator_drag.take().is_some() {
            cx.notify();
            return;
        }

        if self.scrollbar_drag.take().is_some() {
            self.end_long_line_drag();
            if self.long_line_view_active() {
                cx.notify();
            }
            let hovered = self
                .scrollbar_geometry()
                .is_some_and(|geometry| geometry.contains_thumb(event.position));
            self.set_scrollbar_hovered(hovered, cx);
            self.show_scrollbar(cx);
            return;
        }

        if self.finish_free_type_drag(event.position, event.modifiers, cx) {
            return;
        }

        if self.mouse_paste_button == Some(event.button) {
            self.mouse_paste_button = None;
            self.last_mouse_report_point = None;
            self.paste_from_clipboard(cx);
            return;
        }
        self.finish_mouse_gesture(event, false, cx);
    }

    fn finish_mouse_gesture(
        &mut self,
        event: &MouseUpEvent,
        outside: bool,
        cx: &mut Context<Self>,
    ) {
        let mode = self.terminal.lock().mode();
        let modifiers = match event.button {
            MouseButton::Left => match self.left_mouse_gesture.take() {
                Some(LeftMouseGesture::Application { modifiers }) => Some(modifiers),
                Some(LeftMouseGesture::LocalSelection) if outside => {
                    self.selecting = false;
                    self.selection_autoscroll_position = None;
                    cx.notify();
                    return;
                }
                Some(LeftMouseGesture::LocalSelection) => None,
                None => {
                    if !outside
                        && !self.command_folding.deferred
                        && !self.command_gutter_contains(event.position)
                        && !self.selection_allowed(event.modifiers.shift)
                    {
                        self.move_cursor_to_free_type_click(
                            event.position,
                            event.modifiers,
                            mode,
                            cx,
                        );
                    }
                    return;
                }
            },
            MouseButton::Right => {
                let Some(modifiers) = self.tracked_right_application_modifiers.take() else {
                    return;
                };
                Some(modifiers)
            }
            _ => mouse_mode(mode, event.modifiers.shift).then_some(event.modifiers),
        };

        let last_point = self.last_mouse_report_point.take();
        if let Some(modifiers) = modifiers {
            // Outside coordinates are not part of the application's grid.
            let point = last_point
                .filter(|_| outside)
                .unwrap_or_else(|| self.report_point(event.position, mode));
            if let Some(report) = mouse_button_report(point, event.button, modifiers, false, mode) {
                self.send_protocol_bytes(&report, cx);
            }
        } else if event.button == MouseButton::Left || self.selection_allowed(event.modifiers.shift)
        {
            self.finish_selection(event.position, cx);
            if event.button == MouseButton::Left
                && self.selection.is_some_and(|selection| selection.is_empty())
            {
                if !self.move_cursor_to_free_type_click(event.position, event.modifiers, mode, cx) {
                    self.select_command_mark_at_position(event.position, mode, cx);
                }
            }
        } else {
            self.selecting = false;
            self.selection_autoscroll_position = None;
        }
    }

    fn start_free_type_drag_candidate(&mut self, event: &MouseDownEvent, mode: TermMode) -> bool {
        if !free_type_drag_candidate_allowed(self.settings.free_type_mode, mode, event.modifiers) {
            return false;
        }
        if event.button != MouseButton::Left || event.click_count > 1 {
            return false;
        }

        let Some(selection) = self.selection.filter(|selection| !selection.is_empty()) else {
            return false;
        };
        let target = self.terminal_point_for_position(event.position);
        let Some(point) = self.physical_grid_point(target) else {
            return false;
        };
        if !selection_contains_grid_point(selection, point) {
            return false;
        }

        let input_state = self.input_tracker.state();
        let command_text = free_type_selected_command_text(&self.snapshot, selection, &input_state);
        let source_selection = command_text.is_some().then_some(selection);
        let Some(action) = free_type_drag_action(event.modifiers, source_selection.is_some())
        else {
            return false;
        };
        let Some(text) = command_text.or_else(|| self.free_type_selected_text_candidate()) else {
            return false;
        };
        if !free_type_selected_text_can_be_command_input(&text) {
            return false;
        }
        self.free_type_drag = Some(FreeTypeDragState {
            start_position: event.position,
            text,
            source_selection,
            action,
            active: false,
        });
        self.selecting = false;
        self.selection_autoscroll_position = None;
        true
    }

    fn update_free_type_drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.free_type_drag.as_mut() else {
            return false;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            self.free_type_drag = None;
            cx.notify();
            return true;
        }

        if !drag.active && free_type_drag_distance_exceeded(drag.start_position, event.position) {
            drag.active = true;
            cx.notify();
        }
        if let Some(action) =
            free_type_drag_action(event.modifiers, drag.source_selection.is_some())
        {
            drag.action = action;
        }
        true
    }

    fn finish_free_type_drag(
        &mut self,
        position: gpui::Point<Pixels>,
        modifiers: Modifiers,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut drag) = self.free_type_drag.take() else {
            return false;
        };
        if !drag.active {
            cx.notify();
            return true;
        }
        let Some(action) = free_type_drag_action(modifiers, drag.source_selection.is_some()) else {
            log_free_type_terminal(format_args!("drag drop rejected: modifier conflict"));
            cx.notify();
            return true;
        };
        drag.action = action;

        let target = self.terminal_point_for_position(position);
        let accepted = match (drag.action, drag.source_selection) {
            (FreeTypeDragAction::MoveSelection, Some(selection)) => {
                self.send_free_type_selection_move(target, selection, cx)
            }
            (FreeTypeDragAction::CopySelection, _) | (FreeTypeDragAction::MoveSelection, None) => {
                self.send_free_type_command_edit_text(target, &drag.text, false, cx)
            }
            (FreeTypeDragAction::ReplaceCommand, _) => {
                self.send_free_type_command_edit_text(target, &drag.text, true, cx)
            }
        };
        if accepted {
            log_free_type_terminal(format_args!("drag drop accepted: action={:?}", drag.action));
        } else {
            log_free_type_terminal(format_args!("drag drop rejected"));
            cx.notify();
        }
        true
    }

    fn send_free_type_selection_move(
        &mut self,
        target: TerminalPoint,
        selection: TerminalSelection,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(target) = self.physical_terminal_point(target) else {
            return false;
        };
        if !self.terminal_accepts_input() {
            return false;
        }
        let mode = self.terminal.lock().mode();
        if !free_type_mode_allows_command_edit(
            self.settings.free_type_mode,
            mode,
            Modifiers::default(),
        ) {
            return false;
        }
        let input_state = self.input_tracker.state();
        let Some(bytes) =
            free_type_selection_move_bytes(&self.snapshot, selection, target, &input_state, mode)
        else {
            return false;
        };

        // The remote line editor applies the move. An empty payload means that
        // the drop stayed inside the source selection and is already complete.
        self.set_selection(None);
        self.selecting = false;
        self.selection_autoscroll_position = None;
        if bytes.is_empty() {
            cx.notify();
        } else {
            self.send_user_protocol_bytes(&bytes, cx);
        }
        true
    }

    fn move_cursor_to_free_type_click(
        &mut self,
        position: gpui::Point<Pixels>,
        modifiers: Modifiers,
        mode: TermMode,
        cx: &mut Context<Self>,
    ) -> bool {
        if !free_type_mode_allows_command_edit(self.settings.free_type_mode, mode, modifiers) {
            log_free_type_terminal(format_args!(
                "click rejected: {}",
                free_type_mode_command_edit_rejection_reason(
                    self.settings.free_type_mode,
                    mode,
                    modifiers,
                )
                .unwrap_or("unknown")
            ));
            return false;
        }

        let target = self.terminal_point_for_position(position);
        let Some(target) = self.physical_terminal_point(target) else {
            return false;
        };
        let input_state = self.input_tracker.tracked_state();
        if input_state.is_none()
            && let Some(range) = history_search_command_range(&self.snapshot)
        {
            let Some(bytes) = history_search_click_bytes(&self.snapshot, target, range, mode)
            else {
                return false;
            };
            self.set_selection(None);
            self.selecting = false;
            self.selection_autoscroll_position = None;
            self.send_user_protocol_bytes(&bytes, cx);
            return true;
        }
        let Some(cursor_move) =
            active_input_cursor_move(&self.snapshot, target, input_state.as_ref())
        else {
            log_free_type_terminal(format_args!(
                "click rejected: target outside active input row={} col={}",
                target.row, target.col
            ));
            return false;
        };
        let Some(bytes) = free_type_cursor_move_bytes(cursor_move, mode) else {
            log_free_type_terminal(format_args!(
                "click accepted: already at target row={} col={}",
                target.row, target.col
            ));
            return true;
        };

        // The remote shell is still the source of truth. Send regular cursor
        // keys so readline, zsh, and other line editors can apply their own
        // boundaries instead of letting the client mutate terminal state.
        self.set_selection(None);
        self.selecting = false;
        self.selection_autoscroll_position = None;
        log_free_type_terminal(format_args!(
            "click accepted: cursor_delta={}",
            cursor_move.delta
        ));
        self.send_user_protocol_bytes(&bytes, cx);
        true
    }

    pub(super) fn delete_free_type_selection_if_active(
        &mut self,
        mode: TermMode,
        cx: &mut Context<Self>,
    ) -> bool {
        if !free_type_mode_allows_command_edit(
            self.settings.free_type_mode,
            mode,
            Modifiers::default(),
        ) {
            log_free_type_terminal(format_args!(
                "selection delete rejected: {}",
                free_type_mode_command_edit_rejection_reason(
                    self.settings.free_type_mode,
                    mode,
                    Modifiers::default(),
                )
                .unwrap_or("unknown")
            ));
            return false;
        }

        let Some(selection) = self.selection else {
            log_free_type_terminal(format_args!("selection delete rejected: no selection"));
            return false;
        };
        let input_state = self.input_tracker.state();
        let Some(bytes) =
            free_type_selection_delete_bytes(&self.snapshot, selection, &input_state, mode)
        else {
            log_free_type_terminal(format_args!(
                "selection delete rejected: selection outside active input"
            ));
            return false;
        };

        self.set_selection(None);
        self.selecting = false;
        self.selection_autoscroll_position = None;
        log_free_type_terminal(format_args!(
            "selection delete accepted: protocol_bytes={}",
            bytes.len()
        ));
        self.send_user_protocol_bytes(&bytes, cx);
        true
    }

    pub(crate) fn free_type_context_command_edit_availability(
        &self,
        menu: &TerminalContextMenu,
    ) -> (bool, bool) {
        // Check cheap mode, input, and target-row guards before inspecting any
        // selection text so opening the context menu never extracts scrollback.
        if !self.settings.free_type_mode || !self.has_selection() {
            return (false, false);
        }
        let Some(target) = self.physical_terminal_point(menu.target) else {
            return (false, false);
        };
        let Some(terminal) = self.try_render_session() else {
            return (false, false);
        };
        if !self.terminal_accepts_input_with_interactive_state(terminal.is_interactive()) {
            return (false, false);
        }
        let mode = terminal.mode();
        if !free_type_mode_allows_command_edit(
            self.settings.free_type_mode,
            mode,
            Modifiers::default(),
        ) {
            return (false, false);
        }
        let input_state = self.input_tracker.state();
        if active_input_cursor_move(&self.snapshot, target, Some(&input_state)).is_none() {
            return (false, false);
        }
        if self.free_type_selected_text_for(Some(&terminal)).is_none() {
            return (false, false);
        }
        let replace_available =
            free_type_current_command_delete_bytes(&input_state, mode).is_some();
        (true, replace_available)
    }

    fn free_type_command_edit_bytes_for_text(
        &self,
        target: TerminalPoint,
        text: &str,
        replace_current_command: bool,
    ) -> Option<Vec<u8>> {
        let target = self.physical_terminal_point(target)?;
        if !self.terminal_accepts_input() {
            return None;
        }

        let mode = self.terminal.lock().mode();
        if !free_type_mode_allows_command_edit(
            self.settings.free_type_mode,
            mode,
            Modifiers::default(),
        ) {
            return None;
        }

        let input_state = self.input_tracker.state();
        free_type_command_edit_bytes(
            &self.snapshot,
            target,
            &input_state,
            &text,
            replace_current_command,
            mode,
        )
    }

    fn send_free_type_command_edit_text(
        &mut self,
        target: TerminalPoint,
        text: &str,
        replace_current_command: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(bytes) =
            self.free_type_command_edit_bytes_for_text(target, text, replace_current_command)
        else {
            return false;
        };

        // This is a terminal editing intent, not a local buffer mutation. Clear
        // the visual selection and let the remote shell echo the final command.
        self.set_selection(None);
        self.selecting = false;
        self.selection_autoscroll_position = None;
        self.send_user_protocol_bytes(&bytes, cx);
        true
    }

    pub(crate) fn insert_selection_into_free_type_command_from_context_menu(
        &mut self,
        target: TerminalPoint,
        replace_current_command: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(text) = self.free_type_selected_text_candidate() else {
            return;
        };
        self.send_free_type_command_edit_text(target, &text, replace_current_command, cx);
    }

    fn selection_allowed(&self, shift: bool) -> bool {
        !self.settings.selection_requires_shift || shift
    }

    fn command_at_position(&self, position: gpui::Point<Pixels>) -> Option<&str> {
        let bounds = self.bounds.filter(|bounds| bounds.contains(&position))?;
        // Line numbers and timestamps are outside the highlight. The fold
        // control still belongs to the command it operates on.
        if f32::from(position.x - bounds.origin.x)
            < self.terminal_content_padding_x() - f32::from(self.pinned_horizontal_offset())
            && !self.command_gutter_contains(position)
        {
            return None;
        }
        let (painted, offset) = self.painted_viewport();
        let y = f32::from(position.y - bounds.origin.y) - TERMINAL_CONTENT_PADDING;
        let height = self.metrics.line_height_f32();
        // Text drags clamp to the nearest cell. Blank space below a folded
        // viewport must not inherit the command on its last painted row.
        if !(0.0..self.snapshot.rows as f32 * height).contains(&y) {
            return None;
        }
        let row = ((y - offset) / height).floor() as usize;
        painted.lines.get(row)?;
        self.command_at_line(self.displayed_absolute_line(row))
    }

    pub(super) fn dismiss_command_mark_outside(
        &mut self,
        event: &MouseDownEvent,
        _: &mut gpui::Window,
        cx: &mut Context<Self>,
    ) {
        if self.selected_command_mark_id.is_some()
            && self.command_at_position(event.position) != self.selected_command_mark_id.as_deref()
        {
            self.hovered_command_mark_id = None;
            self.select_command_mark_by_id(None, cx);
        }
    }

    fn select_command_mark_at_position(
        &mut self,
        position: gpui::Point<Pixels>,
        mode: TermMode,
        cx: &mut Context<Self>,
    ) {
        if !self.command_actions_available(mode) {
            return;
        }
        let selected = self
            .command_at_position(position)
            .filter(|id| self.selected_command_mark_id.as_deref() != Some(*id))
            .map(str::to_owned);
        if self.set_selected_command_mark(selected) {
            cx.notify();
        }
    }

    pub(crate) fn right_click_paste_requested(&self, mode: TermMode, modifiers: Modifiers) -> bool {
        right_click_paste_requested(self.settings.right_click_action, mode, modifiers)
    }
}

fn mouse_tracking_active(mode: TermMode) -> bool {
    mode.intersects(TermMode::MOUSE_MODE)
}

fn right_click_paste_requested(
    action: TerminalRightClickAction,
    mode: TermMode,
    modifiers: Modifiers,
) -> bool {
    // Shift always reserves the context menu for the terminal.
    !modifiers.shift
        && match action {
            TerminalRightClickAction::Menu => false,
            TerminalRightClickAction::PasteWithoutMouseTracking => !mouse_tracking_active(mode),
            TerminalRightClickAction::PasteAlways => true,
        }
}

fn terminal_selection_autoscroll_delta_rows(
    position_y: Pixels,
    top: Pixels,
    bottom: Pixels,
    line_height: Pixels,
) -> i32 {
    let distance = if position_y < top {
        f32::from(top - position_y)
    } else if position_y > bottom {
        -f32::from(position_y - bottom)
    } else {
        return 0;
    };
    let line_height = f32::from(line_height).max(1.0);
    let rows = (distance.abs() / line_height)
        .ceil()
        .max(1.0)
        .min(TERMINAL_SELECTION_AUTOSCROLL_MAX_ROWS as f32) as i32;
    if distance > 0.0 { rows } else { -rows }
}

fn is_smart_copy_shortcut(event: &KeyDownEvent) -> bool {
    if cfg!(target_os = "macos") {
        return false;
    }
    let modifiers = event.keystroke.modifiers;
    modifiers.control
        && !modifiers.platform
        && !modifiers.alt
        && !modifiers.shift
        && event.keystroke.key.eq_ignore_ascii_case("c")
}

fn terminal_viewport_row_for_position(
    position_y_from_origin: f32,
    smooth_scroll_y_offset: f32,
    line_height: f32,
    viewport_rows: usize,
) -> usize {
    // Mouse hit testing must follow the same fractional-row translation as the paint layer.
    let translated_y = position_y_from_origin - TERMINAL_CONTENT_PADDING - smooth_scroll_y_offset;
    ((translated_y / line_height).floor().max(0.0) as usize).min(viewport_rows.saturating_sub(1))
}

fn is_legacy_terminal_copy_shortcut(key: &str, modifiers: Modifiers) -> bool {
    key == "insert"
        && modifiers.control
        && !modifiers.platform
        && !modifiers.alt
        && !modifiers.shift
}

fn is_legacy_terminal_paste_shortcut(key: &str, modifiers: Modifiers) -> bool {
    key == "insert"
        && modifiers.shift
        && !modifiers.platform
        && !modifiers.alt
        && !modifiers.control
}

fn terminal_link_activation_allowed(modifiers: Modifiers, open_links_with_modifier: bool) -> bool {
    if !open_links_with_modifier {
        return true;
    }

    if cfg!(target_os = "macos") {
        modifiers.platform
    } else {
        modifiers.control
    }
}

fn is_platform_copy_shortcut(event: &KeyDownEvent) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    let modifiers = event.keystroke.modifiers;
    modifiers.platform
        && !modifiers.control
        && !modifiers.alt
        && !modifiers.shift
        && event.keystroke.key.eq_ignore_ascii_case("c")
}

fn smart_copy_selection_is_owned_by_terminal_ui(mode: TermMode) -> bool {
    // In TUI-owned modes Ctrl+C must remain application input even if native
    // still has a stale visual selection from the normal scrollback buffer.
    !mode.contains(TermMode::ALT_SCREEN) && !mouse_tracking_active(mode)
}

fn privilege_prompt_enter_requests_submit(
    key: &str,
    modifiers: Modifiers,
    has_inline_hint: bool,
) -> bool {
    if key != "enter" || modifiers.platform || modifiers.control || modifiers.alt || modifiers.shift
    {
        return false;
    }
    has_inline_hint
}

fn free_type_mode_allows_command_edit(enabled: bool, mode: TermMode, modifiers: Modifiers) -> bool {
    free_type_mode_command_edit_rejection_reason(enabled, mode, modifiers).is_none()
}

fn free_type_mode_command_edit_rejection_reason(
    enabled: bool,
    mode: TermMode,
    modifiers: Modifiers,
) -> Option<&'static str> {
    if !enabled {
        return Some("disabled");
    }
    if mode.contains(TermMode::ALT_SCREEN) {
        return Some("alternate_screen");
    }
    if mouse_tracking_active(mode) {
        return Some("mouse_tracking");
    }
    if modifiers.shift {
        return Some("shift_modifier");
    }
    if modifiers.alt {
        return Some("alt_modifier");
    }
    if modifiers.control {
        return Some("control_modifier");
    }
    if modifiers.platform {
        return Some("platform_modifier");
    }
    None
}

fn free_type_drag_candidate_allowed(enabled: bool, mode: TermMode, modifiers: Modifiers) -> bool {
    if !enabled || mode.contains(TermMode::ALT_SCREEN) || mouse_tracking_active(mode) {
        return false;
    }

    free_type_drag_action(modifiers, true).is_some()
}

fn free_type_drag_action(
    modifiers: Modifiers,
    source_is_active_command_selection: bool,
) -> Option<FreeTypeDragAction> {
    if modifiers.shift || modifiers.platform || (modifiers.alt && modifiers.control) {
        return None;
    }
    if modifiers.alt {
        return Some(FreeTypeDragAction::ReplaceCommand);
    }
    if modifiers.control {
        return Some(FreeTypeDragAction::CopySelection);
    }
    Some(if source_is_active_command_selection {
        FreeTypeDragAction::MoveSelection
    } else {
        // Historical output cannot be deleted, so its legacy drag behavior
        // remains a safe insertion into the verified active command.
        FreeTypeDragAction::CopySelection
    })
}

fn free_type_delete_key_requests_selection_delete(key: &str, modifiers: Modifiers) -> bool {
    matches!(key, "backspace" | "back" | "delete")
        && !modifiers.platform
        && !modifiers.control
        && !modifiers.alt
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FreeTypeClipboardShortcut {
    Copy,
    Cut,
    Paste,
}

impl FreeTypeClipboardShortcut {
    fn accepts_binding(self, configured: Option<TerminalShortcut>, windows: bool) -> bool {
        match configured {
            Some(TerminalShortcut::Paste) => self == Self::Paste,
            Some(TerminalShortcut::Copy) => self == Self::Copy,
            Some(_) => false,
            // Unbinding Ctrl+V on Windows must also disable the free-type fallback.
            None => !(windows && self == Self::Paste),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum TerminalEditorEditOperation {
    Copy,
    Cut,
    PreparePaste,
    DeleteSelection,
}

fn editor_operation_bytes(
    application: TerminalEditorApplication,
    operation: TerminalEditorEditOperation,
) -> &'static [u8] {
    match (application, operation) {
        (
            TerminalEditorApplication::Vim | TerminalEditorApplication::Neovim,
            TerminalEditorEditOperation::Copy,
        ) => b"\x1b[99;1~",
        (
            TerminalEditorApplication::Vim | TerminalEditorApplication::Neovim,
            TerminalEditorEditOperation::Cut,
        ) => b"\x1b[99;2~",
        (
            TerminalEditorApplication::Vim | TerminalEditorApplication::Neovim,
            TerminalEditorEditOperation::PreparePaste,
        ) => b"\x1b[99;3~",
        (
            TerminalEditorApplication::Vim | TerminalEditorApplication::Neovim,
            TerminalEditorEditOperation::DeleteSelection,
        ) => b"\x1b[99;4~",
        (TerminalEditorApplication::Emacs, TerminalEditorEditOperation::Copy) => b"\x1b[99;5~",
        (TerminalEditorApplication::Emacs, TerminalEditorEditOperation::Cut) => b"\x1b[99;6~",
        (TerminalEditorApplication::Emacs, TerminalEditorEditOperation::PreparePaste) => {
            b"\x1b[99;7~"
        }
        (TerminalEditorApplication::Emacs, TerminalEditorEditOperation::DeleteSelection) => {
            b"\x1b[99;8~"
        }
    }
}

fn free_type_clipboard_shortcut(
    key: &str,
    modifiers: Modifiers,
    uses_platform_modifier: bool,
) -> Option<FreeTypeClipboardShortcut> {
    let has_edit_modifier = if uses_platform_modifier {
        modifiers.platform && !modifiers.control
    } else {
        modifiers.control && !modifiers.platform
    };
    if !has_edit_modifier || modifiers.shift || modifiers.alt {
        return None;
    }

    match key.to_ascii_lowercase().as_str() {
        "c" => Some(FreeTypeClipboardShortcut::Copy),
        "x" => Some(FreeTypeClipboardShortcut::Cut),
        "v" => Some(FreeTypeClipboardShortcut::Paste),
        _ => None,
    }
}

fn free_type_selected_text_can_be_command_input(text: &str) -> bool {
    !text.is_empty() && !text.contains(['\r', '\n'])
}

fn free_type_drag_distance_exceeded(
    start: gpui::Point<Pixels>,
    current: gpui::Point<Pixels>,
) -> bool {
    let dx = f32::from(current.x - start.x);
    let dy = f32::from(current.y - start.y);
    dx.hypot(dy) >= TERMINAL_FREE_TYPE_DRAG_THRESHOLD_PX
}

fn selection_contains_grid_point(selection: TerminalSelection, point: TerminalGridPoint) -> bool {
    let (start, end) = selection.normalized();
    match selection.mode {
        TerminalSelectionMode::Block => {
            let line_start = start.line.min(end.line);
            let line_end = start.line.max(end.line);
            let col_start = start.col.min(end.col);
            let col_end = start.col.max(end.col);
            point.line >= line_start
                && point.line <= line_end
                && point.col >= col_start
                && point.col <= col_end
        }
        TerminalSelectionMode::Lines => point.line >= start.line && point.line <= end.line,
        TerminalSelectionMode::Simple | TerminalSelectionMode::Semantic => {
            if point.line < start.line || point.line > end.line {
                return false;
            }
            if start.line == end.line {
                point.col >= start.col && point.col <= end.col
            } else if point.line == start.line {
                point.col >= start.col
            } else if point.line == end.line {
                point.col <= end.col
            } else {
                true
            }
        }
    }
}

#[cfg(test)]
fn active_input_cursor_delta(
    snapshot: &TerminalSnapshot,
    target: TerminalPoint,
    input_state: Option<&TerminalAutosuggestInputState>,
) -> Option<isize> {
    active_input_cursor_move(snapshot, target, input_state).map(|cursor_move| cursor_move.delta)
}

fn active_input_cursor_move(
    snapshot: &TerminalSnapshot,
    target: TerminalPoint,
    input_state: Option<&TerminalAutosuggestInputState>,
) -> Option<FreeTypeCursorMove> {
    let cursor_row = snapshot.lines.get(snapshot.cursor_row)?;
    let target_row = snapshot.lines.get(target.row)?;
    if !cursor_row.active_input {
        return None;
    }

    let width = snapshot.cols.max(1);
    let cursor_col = snapshot.cursor_col.min(width.saturating_sub(1));
    let target_col = target.col.min(width.saturating_sub(1));
    if let Some(state) = input_state
        && let Some(target_index) = active_input_command_target_index(snapshot, target, state)
    {
        return command_cursor_move_to_index(state, target_index);
    }

    if !target_row.active_input {
        return None;
    }

    let (start, end) = active_input_block_bounds(snapshot)?;
    if !(start..=end).contains(&target.row) {
        return None;
    }

    let cursor_offset = grid_offset_from_block_start(snapshot.cursor_row, cursor_col, start, width);
    let raw_target_offset = grid_offset_from_block_start(target.row, target_col, start, width);

    Some(FreeTypeCursorMove::new(
        visible_input_cursor_delta(
            snapshot,
            cursor_offset + start * width,
            raw_target_offset + start * width,
        ),
        FreeTypeCursorBoundary::None,
    ))
}

// Readline can print a real space instead of letting the terminal wrap a
// wide glyph. Without the input buffer this is ambiguous, unlike grid padding.
fn possible_readline_padding(snapshot: &TerminalSnapshot, index: usize) -> bool {
    let row = &snapshot.lines[index];
    row.wrapped
        && row.cells.last().is_some_and(|cell| {
            cell.ch == ' '
                && cell.zerowidth().is_empty()
                && cell.sized().is_none()
                && !cell.style_origin.leading_wide_spacer()
        })
        && !row.cells.iter().rev().nth(1).is_some_and(|cell| cell.wide)
        && snapshot
            .lines
            .get(index + 1)
            .and_then(|next| next.cells.first())
            .is_some_and(|cell| cell.wide)
}

fn visible_input_cursor_delta(snapshot: &TerminalSnapshot, from: usize, to: usize) -> isize {
    let width = snapshot.cols.max(1);
    let steps = (from.min(to)..from.max(to))
        .filter(|offset| {
            let col = offset % width;
            let row = &snapshot.lines[offset / width];
            !row.cells.get(col).is_some_and(|cell| cell.is_padding())
                && (col == 0 || !row.cells.get(col - 1).is_some_and(|cell| cell.wide))
                && (col + 1 != width || !possible_readline_padding(snapshot, offset / width))
        })
        .count() as isize;
    if to < from { -steps } else { steps }
}

fn visible_input_end(snapshot: &TerminalSnapshot, start: usize, end: usize) -> usize {
    let width = snapshot.cols.max(1);
    (start..end)
        .rev()
        .find_map(|offset| {
            let cell = snapshot
                .lines
                .get(offset / width)?
                .cells
                .get(offset % width)?;
            (!cell.is_padding() && (cell.ch != ' ' || !cell.zerowidth().is_empty()))
                .then_some((offset + cell.span()).min(end))
        })
        .unwrap_or(start)
}

fn history_search_command_range(snapshot: &TerminalSnapshot) -> Option<std::ops::Range<usize>> {
    let (start_row, end_row) = active_input_block_bounds(snapshot)?;
    let width = snapshot.cols.max(1);
    let first = Zeroizing::new(snapshot.lines[start_row].text());
    // Readline replaces PS1 with a search prompt; ZLE keeps the command above
    // a separate status line. Recognize those layouts only in the live input.
    for prefix in [
        "(reverse-i-search)",
        "(failed reverse-i-search)",
        "(i-search)",
        "(failed i-search)",
    ] {
        if let Some(search) = first.strip_prefix(prefix) {
            let delimiter = search.find("': ")?;
            let prefix_end = prefix.len() + delimiter + "': ".len();
            let mut byte_offset = 0;
            let start_col = snapshot.lines[start_row].cells.iter().position(|cell| {
                byte_offset += cell.ch.len_utf8() + cell.zerowidth().len();
                byte_offset >= prefix_end
            })? + 1;
            let start = start_row * width + start_col;
            let end = visible_input_end(snapshot, start, (end_row + 1) * width);
            return Some(start..end);
        }
    }
    let status = Zeroizing::new(snapshot.lines.get(end_row + 1)?.text());
    let status = status
        .trim_start()
        .strip_prefix("failing ")
        .unwrap_or(status.trim_start());
    if status.starts_with("bck-i-search:") || status.starts_with("fwd-i-search:") {
        let start = start_row * width;
        return Some(start..visible_input_end(snapshot, start, (end_row + 1) * width));
    }
    None
}

fn history_search_click_bytes(
    snapshot: &TerminalSnapshot,
    target: TerminalPoint,
    range: std::ops::Range<usize>,
    mode: TermMode,
) -> Option<Vec<u8>> {
    let width = snapshot.cols.max(1);
    let target_offset = target
        .row
        .checked_mul(width)?
        .checked_add(target.col.min(width - 1))?;
    if range.is_empty() || target_offset < range.start || target.row > (range.end - 1) / width {
        return None;
    }
    let delta = visible_input_cursor_delta(snapshot, range.end, target_offset.min(range.end));
    if delta.unsigned_abs() > TERMINAL_FREE_TYPE_MAX_CURSOR_STEPS {
        return None;
    }
    // End-of-line accepts incremental search in Readline and ZLE without
    // executing the result. Its stable endpoint avoids the search-prompt cursor.
    let mut bytes = vec![0x05];
    if let Some(motion) = cursor_motion_bytes(delta, mode) {
        bytes.extend_from_slice(&motion);
    }
    Some(bytes)
}

fn active_input_command_target_index(
    snapshot: &TerminalSnapshot,
    target: TerminalPoint,
    input_state: &TerminalAutosuggestInputState,
) -> Option<usize> {
    let cursor_row = snapshot.lines.get(snapshot.cursor_row)?;
    if !cursor_row.active_input {
        return None;
    }
    let width = snapshot.cols.max(1);
    let raw = viewport_grid_offset(target.row, target.col.min(width - 1), width);
    let (range, [index]) = command_positions(snapshot, input_state, [raw])?;
    if !viewport_offset_is_inside_range_row(target.row, range, width) {
        let (first, last) = active_input_block_bounds(snapshot)?;
        if !(first..=last).contains(&target.row)
            || range.start < first * width
            || range.end > (last + 1) * width
        {
            return None;
        }
    }
    Some(index)
}

fn active_input_block_bounds(snapshot: &TerminalSnapshot) -> Option<(usize, usize)> {
    let cursor_row = snapshot.lines.get(snapshot.cursor_row)?;
    if !cursor_row.active_input {
        return None;
    }

    let mut start = snapshot.cursor_row;
    while start > 0
        && snapshot
            .lines
            .get(start - 1)
            .is_some_and(|row| row.active_input)
    {
        start -= 1;
    }

    let mut end = snapshot.cursor_row;
    while end + 1 < snapshot.lines.len()
        && snapshot
            .lines
            .get(end + 1)
            .is_some_and(|row| row.active_input)
    {
        end += 1;
    }

    Some((start, end))
}

fn viewport_grid_offset(row: usize, col: usize, width: usize) -> usize {
    row.saturating_mul(width).saturating_add(col)
}

fn viewport_offset_is_inside_range_row(
    row: usize,
    range: ActiveCommandVisibleRange,
    width: usize,
) -> bool {
    let row_start = row.saturating_mul(width);
    let row_end = row_start.saturating_add(width.saturating_sub(1));
    row_start <= range.end && row_end >= range.start
}

fn grid_offset_from_block_start(row: usize, col: usize, start: usize, width: usize) -> usize {
    row.saturating_sub(start)
        .saturating_mul(width)
        .saturating_add(col)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct ActiveCommandVisibleRange {
    start: usize,
    end: usize,
}

// Match the echoed command from the cursor outwards. A shell editing step can
// span multiple codepoint cells; the occupied columns come from the actual grid.
fn command_positions<const N: usize>(
    snapshot: &TerminalSnapshot,
    state: &TerminalAutosuggestInputState,
    targets: [usize; N],
) -> Option<(ActiveCommandVisibleRange, [usize; N])> {
    let width = snapshot.cols.max(1);
    let cursor = viewport_grid_offset(
        snapshot.cursor_row,
        snapshot.cursor_col.min(width - 1),
        width,
    );
    let limit = snapshot.rows.saturating_mul(width);
    let prefix = state.value.get(..state.cursor_index)?;
    let suffix = state.value.get(state.cursor_index..)?;
    let mut indices = [0; N];
    let mut start = cursor;
    let mut end = cursor;
    let mut hit = |left: usize, right: usize, byte: usize, len: usize| {
        for (index, target) in indices.iter_mut().zip(targets) {
            if left <= target && target < right {
                *index = if target - left < right - target {
                    byte
                } else {
                    byte + len
                };
            }
        }
    };
    let cell_at = |offset: usize| {
        snapshot
            .lines
            .get(offset / width)?
            .cells
            .get(offset % width)
    };
    let policy = snapshot.grapheme_width();
    let estimate = |cluster: &str| -> usize {
        if cluster.is_ascii() {
            return cluster.len();
        }
        if policy == Some(false) {
            cluster
                .chars()
                .filter_map(unicode_width::UnicodeWidthChar::width)
                .sum()
        } else {
            cluster.width().min(2)
        }
    };
    let mut echoed = true;
    for (byte, cluster) in prefix.grapheme_indices(true).rev() {
        let right = start;
        let mut rest = cluster;
        while echoed && !rest.is_empty() {
            let Some(offset) = start.checked_sub(1) else {
                echoed = false;
                break;
            };
            let Some(cell) = cell_at(offset) else {
                echoed = false;
                break;
            };
            start = offset;
            if cell.is_padding()
                || (offset % width != 0 && cell_at(offset - 1).is_some_and(|c| c.wide))
            {
                continue;
            }
            let Some(left) = rest
                .strip_suffix(cell.zerowidth())
                .and_then(|v| v.strip_suffix(cell.ch))
            else {
                echoed = false;
                break;
            };
            rest = left;
        }
        if !echoed {
            if policy.is_none() {
                break;
            }
            start = right.checked_sub(estimate(cluster))?;
        }
        hit(start, right, byte, cluster.len());
    }
    let prefix_echoed = echoed;
    if echoed || policy.is_some() {
        echoed = true;
        for (byte, cluster) in suffix.grapheme_indices(true) {
            let mut rest = cluster;
            let left = end;
            while echoed && !rest.is_empty() {
                let Some(cell) = cell_at(end) else {
                    echoed = false;
                    break;
                };
                if cell.is_padding() {
                    end += 1;
                    continue;
                }
                let Some(right) = rest
                    .strip_prefix(cell.ch)
                    .and_then(|v| v.strip_prefix(cell.zerowidth()))
                else {
                    echoed = false;
                    break;
                };
                rest = right;
                end += cell.span();
            }
            if !echoed {
                if policy.is_none() {
                    break;
                }
                end = left.checked_add(estimate(cluster))?;
            }
            hit(left, end, byte + state.cursor_index, cluster.len());
        }
    }
    if policy.is_none() && (!prefix_echoed || !echoed) {
        // A composed viewport without an authoritative echo has no mode stamp.
        start = cursor.checked_sub(terminal_text_display_width(prefix))?;
        end = cursor.checked_add(terminal_text_display_width(suffix))?;
        indices =
            targets.map(|t| command_cursor_index_for_cell(&state.value, t.saturating_sub(start)));
    } else {
        for (index, target) in indices.iter_mut().zip(targets) {
            if target >= end {
                *index = state.value.len();
            }
        }
    }
    (end <= limit).then_some((ActiveCommandVisibleRange { start, end }, indices))
}

fn terminal_text_display_width(text: &str) -> usize {
    if text.is_ascii() {
        return text.len();
    }
    text.graphemes(true).map(UnicodeWidthStr::width).sum()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct FreeTypeCursorMove {
    delta: isize,
    boundary: FreeTypeCursorBoundary,
}

impl FreeTypeCursorMove {
    fn new(delta: isize, boundary: FreeTypeCursorBoundary) -> Self {
        Self { delta, boundary }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum FreeTypeCursorBoundary {
    None,
    CommandStart,
    CommandEnd,
}

fn command_cursor_move_to_index(
    input_state: &TerminalAutosuggestInputState,
    target_index: usize,
) -> Option<FreeTypeCursorMove> {
    let delta = command_cursor_delta_between(input_state, target_index)?;
    let boundary = if target_index == 0 && input_state.cursor_index != 0 {
        FreeTypeCursorBoundary::CommandStart
    } else if target_index == input_state.value.len()
        && input_state.cursor_index != input_state.value.len()
    {
        FreeTypeCursorBoundary::CommandEnd
    } else {
        FreeTypeCursorBoundary::None
    };
    Some(FreeTypeCursorMove::new(delta, boundary))
}

fn command_cursor_index_for_cell(text: &str, target_cell: usize) -> usize {
    if text.is_ascii() {
        return target_cell.min(text.len());
    }
    let mut cell_cursor = 0usize;
    for (byte_index, grapheme) in text.grapheme_indices(true) {
        if target_cell <= cell_cursor {
            return byte_index;
        }

        let width = grapheme.width();
        let next_cell_cursor = cell_cursor.saturating_add(width);
        if target_cell < next_cell_cursor {
            // Wide cells and composed graphemes do not have a legal cursor stop
            // in the middle. Pick the nearest boundary so a click inside them
            // still moves by one remote editor step.
            let before_distance = target_cell.saturating_sub(cell_cursor);
            let after_distance = next_cell_cursor.saturating_sub(target_cell);
            return if before_distance >= after_distance {
                byte_index + grapheme.len()
            } else {
                byte_index
            };
        }
        cell_cursor = next_cell_cursor;
    }
    text.len()
}

fn command_cursor_step_count(text: &str) -> usize {
    text.graphemes(true).count()
}

fn free_type_selection_delete_bytes(
    snapshot: &TerminalSnapshot,
    selection: TerminalSelection,
    input_state: &TerminalAutosuggestInputState,
    mode: TermMode,
) -> Option<Vec<u8>> {
    let range = free_type_selection_command_range(snapshot, selection, input_state)?;
    command_delete_bytes(input_state, range, mode)
}

fn command_delete_bytes(
    input_state: &TerminalAutosuggestInputState,
    (start_index, end_index): (usize, usize),
    mode: TermMode,
) -> Option<Vec<u8>> {
    if start_index >= end_index {
        return None;
    }

    let delete_count = command_cursor_step_count(&input_state.value[start_index..end_index]);
    if delete_count == 0 || delete_count > TERMINAL_FREE_TYPE_MAX_CURSOR_STEPS {
        return None;
    }

    let cursor_move = command_cursor_move_to_index(input_state, end_index)?;
    let mut bytes = free_type_cursor_move_bytes(cursor_move, mode).unwrap_or_default();
    for _ in 0..delete_count {
        // Ctrl+H is the portable backward-delete editing command across Bash
        // Readline, Zsh ZLE, and Fish insertion keymaps. CSI 3~ may be unbound
        // by ZLE, while physical Backspace/DEL remains user-configurable.
        bytes.push(0x08);
    }
    Some(bytes)
}

fn free_type_selected_command_text(
    snapshot: &TerminalSnapshot,
    selection: TerminalSelection,
    input_state: &TerminalAutosuggestInputState,
) -> Option<String> {
    let (start_index, end_index) =
        free_type_selection_command_range(snapshot, selection, input_state)?;
    (start_index < end_index).then(|| input_state.value[start_index..end_index].to_string())
}

fn free_type_selection_cut_payload(
    snapshot: &TerminalSnapshot,
    selection: TerminalSelection,
    input_state: &TerminalAutosuggestInputState,
    mode: TermMode,
) -> Option<(String, Vec<u8>)> {
    let range = free_type_selection_command_range(snapshot, selection, input_state)?;
    let bytes = command_delete_bytes(input_state, range, mode)?;
    Some((input_state.value[range.0..range.1].to_owned(), bytes))
}

fn free_type_selection_move_bytes(
    snapshot: &TerminalSnapshot,
    selection: TerminalSelection,
    target: TerminalPoint,
    input_state: &TerminalAutosuggestInputState,
    mode: TermMode,
) -> Option<Vec<u8>> {
    let (source_start, source_end) =
        free_type_selection_command_range(snapshot, selection, input_state)?;
    let target_index = active_input_command_target_index(snapshot, target, input_state)?;
    if source_start <= target_index && target_index <= source_end {
        return Some(Vec::new());
    }

    let selected_text = input_state.value.get(source_start..source_end)?;
    let delete_count = command_cursor_step_count(selected_text);
    if delete_count == 0 || delete_count > TERMINAL_FREE_TYPE_MAX_CURSOR_STEPS {
        return None;
    }

    if target_index > source_end {
        // Insert first when moving right. Vi insertion keymaps cannot always
        // move their cursor past the final character, while inserting at the
        // current end and then returning to the source is portable.
        let mut bytes = free_type_cursor_move_bytes(
            command_cursor_move_to_index(input_state, target_index)?,
            mode,
        )
        .unwrap_or_default();
        bytes.extend_from_slice(selected_text.as_bytes());

        let mut expanded_value = input_state.value.clone();
        expanded_value.insert_str(target_index, selected_text);
        let expanded_state = TerminalAutosuggestInputState {
            value: expanded_value,
            cursor_index: target_index + selected_text.len(),
            is_cursor_at_end: target_index == input_state.value.len(),
        };
        let source_move = command_cursor_move_to_index(&expanded_state, source_end)?;
        bytes
            .extend_from_slice(&free_type_cursor_move_bytes(source_move, mode).unwrap_or_default());
        for _ in 0..delete_count {
            bytes.push(0x08);
        }
        return Some(bytes);
    }

    let mut bytes =
        free_type_cursor_move_bytes(command_cursor_move_to_index(input_state, source_end)?, mode)
            .unwrap_or_default();
    for _ in 0..delete_count {
        bytes.push(0x08);
    }

    let mut remaining_value = input_state.value.clone();
    remaining_value.replace_range(source_start..source_end, "");
    let remaining_state = TerminalAutosuggestInputState {
        value: remaining_value,
        cursor_index: source_start,
        is_cursor_at_end: source_start == input_state.value.len() - (source_end - source_start),
    };
    let post_delete_move = command_cursor_move_to_index(&remaining_state, target_index)?;
    bytes.extend_from_slice(
        &free_type_cursor_move_bytes(post_delete_move, mode).unwrap_or_default(),
    );
    bytes.extend_from_slice(selected_text.as_bytes());
    Some(bytes)
}

pub(super) fn terminal_prompt_input(
    snapshot: &TerminalSnapshot,
    start: oxideterm_terminal::TerminalCommandPosition,
) -> Option<Zeroizing<String>> {
    if snapshot.display_offset != 0
        || snapshot.cursor_shape == oxideterm_terminal::TerminalCursorShape::Hidden
    {
        return None;
    }
    let first_row = start.line.checked_sub(snapshot.scrollback_lines)?;
    let last_row = snapshot.cursor_row;
    if first_row > last_row
        || start.column >= snapshot.cols
        || (first_row == last_row && snapshot.cursor_col < start.column)
    {
        return None;
    }
    let cursor_row = snapshot.lines.get(last_row)?;
    // Text beyond the cursor can be a suffix, a completion menu, or shell ghost text.
    // Without a shell buffer protocol none is safe to treat as an editable whole line.
    if cursor_row.wrapped
        || cursor_row
            .cells
            .get(snapshot.cursor_col..)?
            .iter()
            .any(|cell| cell.ch != ' ' || !cell.zerowidth().is_empty())
    {
        return None;
    }
    let mut text = Zeroizing::new(String::new());
    for index in first_row..=last_row {
        let row = snapshot.lines.get(index)?;
        if !row.active_input
            || (index < last_row && (!row.wrapped || possible_readline_padding(snapshot, index)))
        {
            return None;
        }
        let begin = if index == first_row { start.column } else { 0 };
        let end = if index == last_row {
            snapshot.cursor_col
        } else {
            snapshot.cols
        };
        let mut column = begin;
        while column < end {
            let cell = row.cells.get(column)?;
            if cell.is_padding() {
                column += 1;
                continue;
            }
            let span = cell.span();
            if cell.ch.is_control() || column + span > end {
                return None;
            }
            text.push(cell.ch);
            text.push_str(cell.zerowidth());
            column += span;
        }
    }
    (text.chars().count() <= TERMINAL_FREE_TYPE_MAX_CURSOR_STEPS).then_some(text)
}

pub(super) fn terminal_autosuggest_edit_bytes(
    state: &TerminalAutosuggestInputState,
    command: &str,
    execute: bool,
    mode: TermMode,
) -> Option<Zeroizing<Vec<u8>>> {
    if !state.is_cursor_at_end || state.cursor_index != state.value.len() {
        return None;
    }
    let mut bytes = if let Some(suffix) = command.strip_prefix(&state.value) {
        Zeroizing::new(suffix.as_bytes().to_vec())
    } else {
        if !free_type_selected_text_can_be_command_input(command) {
            return None;
        }
        // Reuse the terminal's bounded line-editing protocol; never assume Ctrl+U
        // is bound to whole-line replacement in the remote shell.
        let mut bytes = Zeroizing::new(free_type_current_command_delete_bytes(state, mode)?);
        bytes.extend_from_slice(command.as_bytes());
        bytes
    };
    if execute {
        bytes.push(b'\r');
    }
    Some(bytes)
}

pub(super) fn terminal_autosuggest_clear_bytes(
    state: &TerminalAutosuggestInputState,
    mode: TermMode,
) -> Option<Zeroizing<Vec<u8>>> {
    if !state.is_cursor_at_end || state.cursor_index != state.value.len() || state.value.is_empty()
    {
        return None;
    }
    Some(Zeroizing::new(free_type_current_command_delete_bytes(
        state, mode,
    )?))
}

fn free_type_current_command_delete_bytes(
    input_state: &TerminalAutosuggestInputState,
    mode: TermMode,
) -> Option<Vec<u8>> {
    // ZLE may erase one scalar while Readline erases a whole grapheme. At the
    // command end, scalar-count backspaces clear both: extra deletes stop at
    // the line boundary rather than leaving a combining character's base.
    let delete_count = input_state.value.chars().count();
    if delete_count > TERMINAL_FREE_TYPE_MAX_CURSOR_STEPS {
        return None;
    }

    let mut bytes = free_type_cursor_move_bytes(
        command_cursor_move_to_index(input_state, input_state.value.len())?,
        mode,
    )
    .unwrap_or_default();
    for _ in 0..delete_count {
        bytes.push(0x08);
    }
    Some(bytes)
}

fn free_type_command_edit_bytes(
    snapshot: &TerminalSnapshot,
    target: TerminalPoint,
    input_state: &TerminalAutosuggestInputState,
    text: &str,
    replace_current_command: bool,
    mode: TermMode,
) -> Option<Vec<u8>> {
    // Build editor keystrokes only; the remote line editor remains authoritative.
    if !free_type_selected_text_can_be_command_input(text) {
        return None;
    }

    let cursor_move = active_input_cursor_move(snapshot, target, Some(input_state))?;
    let mut bytes = if replace_current_command {
        free_type_current_command_delete_bytes(input_state, mode)?
    } else {
        free_type_cursor_move_bytes(cursor_move, mode).unwrap_or_default()
    };
    bytes.extend_from_slice(text.as_bytes());
    Some(bytes)
}

fn free_type_selection_command_range(
    snapshot: &TerminalSnapshot,
    selection: TerminalSelection,
    input_state: &TerminalAutosuggestInputState,
) -> Option<(usize, usize)> {
    if !matches!(
        selection.mode,
        TerminalSelectionMode::Simple
            | TerminalSelectionMode::Semantic
            | TerminalSelectionMode::Lines
    ) || selection.is_empty()
    {
        return None;
    }

    let (block_start, block_end) = active_input_block_bounds(snapshot)?;
    let width = snapshot.cols.max(1);
    let (selection_start, selection_end) = selection.normalized();
    let base = block_start * width;
    let start = base + selection_point_offset(snapshot, selection_start, block_start, width)?;
    let end = base + selection_point_offset(snapshot, selection_end, block_start, width)? + 1;
    let (range, [first, last]) = command_positions(snapshot, input_state, [start, end])?;
    if range.start < base
        || range.end > (block_end + 1) * width
        || start >= range.end
        || end <= range.start
    {
        return None;
    }
    Some((first.min(last), first.max(last)))
}

fn selection_point_offset(
    snapshot: &TerminalSnapshot,
    point: TerminalGridPoint,
    block_start: usize,
    width: usize,
) -> Option<usize> {
    let row = viewport_row_for_selection_line(snapshot, point.line)?;
    snapshot
        .lines
        .get(row)
        .is_some_and(|row| row.active_input)
        .then_some(())?;
    Some(grid_offset_from_block_start(
        row,
        point.col.min(width.saturating_sub(1)),
        block_start,
        width,
    ))
}

fn viewport_row_for_selection_line(snapshot: &TerminalSnapshot, line: i32) -> Option<usize> {
    let row = line + snapshot.display_offset as i32;
    usize::try_from(row).ok().filter(|row| *row < snapshot.rows)
}

fn command_cursor_delta_between(
    input_state: &TerminalAutosuggestInputState,
    target_index: usize,
) -> Option<isize> {
    if target_index > input_state.value.len()
        || !input_state.value.is_char_boundary(target_index)
        || input_state.cursor_index > input_state.value.len()
        || !input_state.value.is_char_boundary(input_state.cursor_index)
    {
        return None;
    }

    if target_index > input_state.cursor_index {
        Some(
            command_cursor_step_count(&input_state.value[input_state.cursor_index..target_index])
                as isize,
        )
    } else {
        Some(
            -(command_cursor_step_count(&input_state.value[target_index..input_state.cursor_index])
                as isize),
        )
    }
}

fn free_type_cursor_move_bytes(cursor_move: FreeTypeCursorMove, mode: TermMode) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    if cursor_move.delta.unsigned_abs() > 1 {
        match cursor_move.boundary {
            FreeTypeCursorBoundary::CommandStart => bytes.extend_from_slice(home_key_bytes(mode)),
            FreeTypeCursorBoundary::CommandEnd => bytes.extend_from_slice(end_key_bytes(mode)),
            FreeTypeCursorBoundary::None => {}
        }
    }
    // Boundary keys let Vi insertion modes reach the position after the final
    // character. Repeated arrows are a fallback for ZLE keymaps that leave the
    // xterm Home/End sequences unbound.
    if let Some(motion) = cursor_motion_bytes(cursor_move.delta, mode) {
        bytes.extend_from_slice(&motion);
    }
    (!bytes.is_empty()).then_some(bytes)
}

fn home_key_bytes(mode: TermMode) -> &'static [u8] {
    if mode.contains(TermMode::APP_CURSOR) {
        b"\x1bOH"
    } else {
        b"\x1b[H"
    }
}

fn end_key_bytes(mode: TermMode) -> &'static [u8] {
    if mode.contains(TermMode::APP_CURSOR) {
        b"\x1bOF"
    } else {
        b"\x1b[F"
    }
}

fn cursor_motion_bytes(delta: isize, mode: TermMode) -> Option<Vec<u8>> {
    if delta == 0 {
        return None;
    }

    let app_cursor = mode.contains(TermMode::APP_CURSOR);
    let sequence = match (delta.is_positive(), app_cursor) {
        (true, true) => b"\x1bOC".as_slice(),
        (true, false) => b"\x1b[C".as_slice(),
        (false, true) => b"\x1bOD".as_slice(),
        (false, false) => b"\x1b[D".as_slice(),
    };
    let steps = delta.unsigned_abs();
    if steps > TERMINAL_FREE_TYPE_MAX_CURSOR_STEPS {
        return None;
    }

    let mut bytes = Vec::with_capacity(sequence.len() * steps);
    for _ in 0..steps {
        bytes.extend_from_slice(sequence);
    }
    Some(bytes)
}

fn snapshot_text_from_rows(rows: &[TerminalRow]) -> String {
    let mut out = String::new();
    for (i, row) in rows.iter().enumerate() {
        if i != 0 {
            out.push('\n');
        }
        let start = out.len();
        for (_, cell) in row.text_cells() {
            out.push(cell.ch);
            out.push_str(cell.zerowidth());
        }
        out.truncate(start + out[start..].trim_end().len());
    }
    out
}

fn privilege_prompt_text_from_snapshot(snapshot: &TerminalSnapshot) -> String {
    let Some(cursor_row) = snapshot.lines.get(snapshot.cursor_row) else {
        return snapshot_text_from_rows(&snapshot.lines);
    };

    if !cursor_row.active_input {
        return snapshot_text_from_rows(std::slice::from_ref(cursor_row));
    }

    let mut start = snapshot.cursor_row;
    while start > 0
        && snapshot
            .lines
            .get(start - 1)
            .is_some_and(|row| row.active_input)
    {
        start -= 1;
    }

    let mut end = snapshot.cursor_row;
    while end + 1 < snapshot.lines.len()
        && snapshot
            .lines
            .get(end + 1)
            .is_some_and(|row| row.active_input)
    {
        end += 1;
    }

    // Privilege prompts should be detected from the live input area, not the
    // whole viewport. Full-screen scans can either miss SSH prompts when chrome
    // rows trail the cursor or, worse, match stale sudo prompts in scrollback.
    snapshot_text_from_rows(&snapshot.lines[start..=end])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{rc::Rc, sync::Arc};

    use crate::SharedTerminalCommandHistory;
    use crate::app::TERMINAL_SEARCH_DEBOUNCE;
    use gpui::{AppContext, IntoElement, Render, ScrollDelta, TestAppContext, Window, div, point};
    #[cfg(unix)]
    use oxideterm_terminal::{
        GraphicsOptions, LocalPtyConfig, ShellInfo, TerminalEditorClipboardOperation,
        TerminalEncoding, TerminalSession, VIM_FREE_TYPE_INTEGRATION_SOURCE,
    };
    use oxideterm_terminal::{TerminalAttrs, TerminalCell, TerminalColor, TerminalCursorShape};
    use oxideterm_terminal::{
        TerminalEditorApplication, TerminalEditorCapabilities, TerminalEditorIntegrationEvent,
        TerminalEditorMode, TerminalEditorSelection, TerminalEvent,
    };

    struct TerminalScrollTestRoot;

    impl Render for TerminalScrollTestRoot {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    fn ssh_history_pane(
        preferences: TerminalUiPreferences,
        window: &mut Window,
        cx: &mut Context<TerminalPane>,
    ) -> TerminalPane {
        let mut pane =
            TerminalPane::new_recording_playback(24, 8, preferences, window, cx).unwrap();
        pane.session_kind = oxideterm_terminal::TerminalSessionKind::SshPty;
        pane.test_accepts_input = true;
        pane
    }

    fn inference_preferences() -> TerminalUiPreferences {
        TerminalUiPreferences {
            auto_detect_command_boundaries: true,
            ..Default::default()
        }
    }

    fn command_frame(pane: &mut TerminalPane, output: &[u8], cx: &mut Context<TerminalPane>) {
        pane.terminal.lock().feed_recording_output(output);
        pane.tick(cx);
        pane.snapshot = pane.terminal.lock().snapshot();
        pane.refresh_command_folding();
    }

    #[gpui::test]
    fn command_inference_keeps_outer_protocol_and_nested_folds_across_reflow(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                let mut pane = ssh_history_pane(
                    TerminalUiPreferences {
                        command_folding_enabled: true,
                        ..inference_preferences()
                    },
                    window,
                    cx,
                );
                pane.session_kind = oxideterm_terminal::TerminalSessionKind::LocalPty;
                pane
            })
        });
        pane.update(cx, |pane, cx| {
            command_frame(
                pane,
                b"\x1b]133;A\x07$ \x1b]133;B\x07docker exec -it abc sh\r\n\x1b]133;C\x07sh-5.1# ",
                cx,
            );
            let outer = pane.command_marks[0].command_id.clone();
            pane.send_user_protocol_bytes(b"ls -al", cx);
            pane.send_user_protocol_bytes(b"\r", cx);
            command_frame(
                pane,
                b"ls -al\r\nlong-directory-name-123456789\r\ntwo\r\nsh-5.1# ",
                cx,
            );
            let inner = pane.command_marks[1].command_id.clone();
            assert_eq!(
                pane.command_mark_id_at_absolute_line(2).as_ref(),
                Some(&inner)
            );
            pane.select_command_mark_by_id(Some(inner.clone()), cx);
            pane.toggle_command_fold(&inner, cx);
            let mut preferences = pane.preferences.clone();
            for (guides, cols) in [(false, 14), (true, 24)] {
                preferences.command_folding_enabled = guides;
                pane.set_preferences(preferences.clone(), cx);
                pane.terminal
                    .lock()
                    .resize_with_cell_size(cols, 8, 8, 16)
                    .unwrap();
                command_frame(pane, b"", cx);
                assert_eq!(pane.selected_command_mark_id.as_ref(), Some(&inner));
                assert_eq!(pane.collapsed_command_ids(), [inner.clone()].into());
                let mark = pane.mark_by_id(&inner).unwrap();
                assert_eq!(
                    pane.terminal
                        .lock()
                        .try_command_output(mark, mark.copyable_command())
                        .as_deref(),
                    Some("ls -al\nlong-directory-name-123456789\ntwo")
                );
            }
            pane.send_user_protocol_bytes(b"pwd\r", cx);
            command_frame(pane, b"pwd\r\n/app\r\nsh-5.1# ", cx);
            assert!(!pane.mark_by_id(&outer).unwrap().is_closed);
            assert_eq!(pane.command_facts().len(), 1);
            assert_eq!(
                pane.terminal
                    .lock()
                    .try_command_output(&pane.command_marks[2], None)
                    .as_deref(),
                Some("/app")
            );
            pane.send_user_protocol_bytes(b"exit\r", cx);
            command_frame(
                pane,
                b"exit\r\n\x1b]133;D;7\x07\x1b]133;A\x07$ \x1b]133;B\x07",
                cx,
            );
            pane.send_user_protocol_bytes(b"ll\r", cx);
            command_frame(pane, b"ll\r\n\x1b]133;C\x07listing\r\n\x1b]133;D;0\x07", cx);
            assert_eq!(
                pane.command_marks
                    .iter()
                    .map(|m| (m.copyable_command(), m.exit_code))
                    .collect::<Vec<_>>(),
                [
                    (Some("docker exec -it abc sh"), Some(7)),
                    (Some("ls -al"), None),
                    (Some("pwd"), None),
                    (Some("exit"), None),
                    (Some("ll"), Some(0))
                ]
            );
            assert_eq!(pane.command_facts().len(), 2);
            pane.toggle_command_fold(&outer, cx);
            assert_eq!(pane.collapsed_command_ids(), [outer.clone()].into());
            assert_eq!(
                pane.command_mark_id_at_absolute_line(1).as_ref(),
                Some(&outer)
            );
            assert_eq!(
                pane.next_command_mark_id_after_line(0).as_ref(),
                Some(&pane.command_marks[4].command_id)
            );
            pane.toggle_command_fold(&outer, cx);
            assert_eq!(pane.collapsed_command_ids(), [inner.clone()].into());
            let pwd = pane.command_marks[2].command_id.clone();
            pane.toggle_command_fold(&pwd, cx);
            pane.toggle_command_fold(&outer, cx);
            let hit = pane.terminal.lock().search_matches("two").remove(0);
            pane.scroll_to_search_match(&hit, cx);
            assert_eq!(pane.collapsed_command_ids(), [pwd.clone()].into());
            assert!(
                pane.displayed_snapshot()
                    .lines
                    .iter()
                    .any(|row| row.text().trim() == "two")
            );
            pane.toggle_command_fold(&inner, cx);
            pane.handle_terminal_event(
                TerminalEvent::CommandMark(
                    oxideterm_terminal::TerminalCommandMarkEvent::HistoryTrimmed { lines: 2 },
                ),
                cx,
            );
            pane.refresh_command_folding();
            assert_eq!(pane.collapsed_command_ids(), [pwd].into());
        });
    }

    #[gpui::test]
    fn command_inference_keeps_folded_output_hidden_between_resize_frames(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| ssh_history_pane(inference_preferences(), window, cx))
        });
        pane.update(cx, |pane, cx| {
            command_frame(pane, b"before-123456789\r\n$ ", cx);
            pane.send_user_protocol_bytes(b"run\r", cx);
            command_frame(
                pane,
                b"run\r\none\r\ntwo\r\nthree\r\nfour\r\nfive\r\n$ ",
                cx,
            );
            let id = pane.command_mark_id_at_absolute_line(1).unwrap();
            pane.toggle_command_fold(&id, cx);
            let check_frame =
                |pane: &mut TerminalPane, (cols, rows, header): (usize, usize, usize)| {
                    let (frame, _, _) = pane.render_snapshot_for_smooth_scroll();
                    assert_eq!((frame.cols, frame.rows), (cols, rows));
                    assert_eq!(frame.lines[header].text().trim_end(), "$ run");
                    assert_eq!(frame.lines[header + 1].text().trim_end(), "");
                    assert_eq!(frame.lines[header + 2].text().trim_end(), "$");
                    assert_eq!(pane.displayed_absolute_line(header + 2), header + 6);
                };
            let mut previous = (24, 8, 1);
            for next @ (cols, rows, _) in [(24, 5, 1), (12, 5, 2), (24, 8, 1)] {
                pane.resize_grid(cols, rows, cx).unwrap();
                // The grid has changed but the pane has not drained Reflowed yet.
                pane.refresh_command_folding();
                check_frame(pane, previous);
                assert_eq!(pane.command_fold_state(&id), None);
                pane.handle_mouse_down(
                    &MouseDownEvent {
                        button: MouseButton::Left,
                        position: point(
                            px(pane.terminal_content_padding_x() + 3.),
                            px(TERMINAL_CONTENT_PADDING) + pane.metrics.line_height * 1.5,
                        ),
                        click_count: 2,
                        ..Default::default()
                    },
                    cx,
                );
                assert_eq!(pane.terminal.lock().selection(), None);
                pane.tick(cx);
                if rows == 5 {
                    // The folded viewport needs history above the raw five rows.
                    let owner = pane.terminal.clone();
                    let _busy = owner.lock();
                    pane.refresh_command_folding();
                    check_frame(pane, previous);
                    assert_eq!(pane.command_fold_state(&id), None);
                }
                pane.refresh_command_folding();
                check_frame(pane, next);
                assert_eq!(pane.command_fold_state(&id), Some(true));
                previous = next;
            }

            pane.resize_grid(24, 6, cx).unwrap();
            let alternate = {
                let mut terminal = pane.terminal.lock();
                terminal.feed_recording_output(b"\x1b[?1049h\x1b[Heditor");
                terminal.snapshot()
            };
            pane.snapshot = pane.stamp_snapshot(alternate);
            pane.refresh_command_folding();
            assert_eq!(
                pane.displayed_snapshot().lines[0].text().trim_end(),
                "editor"
            );
        });
    }

    #[gpui::test]
    fn command_inference_rebases_once_when_output_trims_history_after_resize(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                ssh_history_pane(
                    TerminalUiPreferences {
                        scrollback_lines: 2,
                        ..inference_preferences()
                    },
                    window,
                    cx,
                )
            })
        });
        pane.update(cx, |pane, cx| {
            command_frame(pane, b"a\r\nb\r\nc\r\nd\r\n$ ", cx);
            pane.send_user_protocol_bytes(b"pwd\r", cx);
            command_frame(pane, b"pwd\r\n/work\r\n$ ", cx);
            let id = pane.command_mark_id_at_absolute_line(4).unwrap();
            pane.select_command_mark_by_id(Some(id.clone()), cx);
            pane.terminal
                .lock()
                .resize_with_cell_size(30, 8, 8, 16)
                .unwrap();
            // One frame contains both a reflow and a one-line eviction.
            command_frame(pane, b"\r\nx\r\ny\r\nz\r\n", cx);
            assert_eq!(pane.selected_command_mark_id.as_ref(), Some(&id));
            assert_eq!(pane.command_mark_start_line(&id), Some(3));
            let marks = pane.command_marks();
            assert_eq!(
                pane.terminal
                    .lock()
                    .try_command_output(&marks[0], None)
                    .as_deref(),
                Some("/work")
            );
        });
    }

    #[gpui::test]
    fn command_inference_reuses_audited_input_when_shell_execution_arrives(
        cx: &mut TestAppContext,
    ) {
        use oxideterm_terminal::TerminalCommandMarkDetectionSource::UserInputObserved;
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        for (infer, separate_echo, protocol) in [
            (true, true, "133;C;cmdline_url=pwd"),
            (true, false, "133;C"),
            (false, false, "133;C;cmdline_url=pwd"),
        ] {
            let pane = cx.update(|window, cx| {
                cx.new(|cx| {
                    ssh_history_pane(
                        TerminalUiPreferences {
                            auto_detect_command_boundaries: infer,
                            ssh_client_side_history_fallback: false,
                            ..Default::default()
                        },
                        window,
                        cx,
                    )
                })
            });
            pane.update(cx, |pane, cx| {
                command_frame(pane, b"\x1b]7;file://host/tmp\x07$ ", cx);
                pane.send_user_protocol_bytes(b"pwd\r", cx);
                // Playback has no audit service. Submit at the same boundary as a live audit.
                let id = pane
                    .begin_command_mark("pwd", UserInputObserved, cx)
                    .unwrap();
                let echo = if separate_echo {
                    command_frame(pane, b"pwd\r\n", cx);
                    pane.select_command_mark_by_id(Some(id.clone()), cx);
                    ""
                } else {
                    "pwd\r\n"
                };
                let output = format!("{echo}\x1b]{protocol}\x07/tmp\r\n\x1b]133;D;2\x07");
                command_frame(pane, output.as_bytes(), cx);
                let facts = pane.command_facts();
                assert_eq!(facts.len(), 1);
                assert_eq!(facts[0].client_mark_id, id);
                assert_eq!(facts[0].command.as_deref(), Some("pwd"));
                assert_eq!(facts[0].exit_code, Some(2));
                assert_eq!(pane.command_mark_id_at_absolute_line(1), Some(id.clone()));
                if separate_echo {
                    assert_eq!(pane.selected_command_mark_id.as_ref(), Some(&id));
                }
            });
        }
    }

    #[gpui::test]
    fn command_inference_does_not_copy_a_following_submission_or_prompt_header(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| ssh_history_pane(inference_preferences(), window, cx))
        });
        pane.update(cx, |pane, cx| {
            command_frame(pane, b"$ ", cx);
            pane.send_user_protocol_bytes(b"printf x\r", cx);
            command_frame(pane, b"printf x\r\nx$ ", cx);
            pane.send_user_protocol_bytes(b"pwd\r", cx);
            command_frame(pane, b"pwd\r\n/tmp\r\n$ ", cx);
            let first = &pane.command_marks[0];
            assert_eq!(first.copyable_command(), Some("printf x"));
            assert_eq!(pane.terminal.lock().try_command_output(first, None), None);
            assert_eq!(pane.command_mark_id_at_absolute_line(2), None);

            command_frame(pane, b"\r\n~/repo ......\r\n$ ", cx);
            pane.send_user_protocol_bytes(b"check\r", cx);
            command_frame(
                pane,
                b"check\r\ntests/a.py ......\r\n~/repo ......\r\n$ ",
                cx,
            );
            let mark = &pane.command_marks[1];
            assert_eq!(
                pane.terminal
                    .lock()
                    .try_command_output(mark, None)
                    .as_deref(),
                Some("tests/a.py ......")
            );
            assert_eq!(pane.command_mark_id_at_absolute_line(7), None);
        });
    }

    #[gpui::test]
    fn command_inference_splits_ssh_typeahead_and_waits_for_the_actual_prompt(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| ssh_history_pane(inference_preferences(), window, cx))
        });
        pane.update(cx, |pane, cx| {
            command_frame(pane, b"~/repo $ ", cx);
            pane.send_user_protocol_bytes(b"pwd\r", cx);
            pane.send_user_protocol_bytes(b"run\r", cx);
            // A prompt-shaped output row with a same-length suffix is not the queued echo.
            command_frame(
                pane,
                b"pwd\r\n/repo\r\n~/repo $ log\r\n~/repo $ run\r\n> ",
                cx,
            );
            command_frame(pane, b"ready\r\n/tmp/report $ ", cx);
            assert_eq!(pane.command_marks.len(), 2);
            assert_eq!(pane.command_marks[1].copyable_command(), Some("run"));
            assert!(!pane.command_marks[1].can_copy_output());
            command_frame(pane, b"\r\ndone\r\n~/repo $ ", cx);
            let terminal = pane.terminal.lock();
            assert_eq!(
                terminal
                    .try_command_output(&pane.command_marks[0], None)
                    .as_deref(),
                Some("/repo\n~/repo $ log")
            );
            assert_eq!(
                terminal
                    .try_command_output(&pane.command_marks[1], None)
                    .as_deref(),
                Some("> ready\n/tmp/report $\ndone")
            );
        });
    }

    #[gpui::test]
    fn command_inference_keeps_empty_enters_out_of_ssh_output(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        for (more, first, rest, expected) in [
            (false, "run\r\none\r\n$ \r\n$ ", "", "one"),
            (
                false,
                "run\r\none\r\n$ \r\ntwo\r\n$ \r\n$ ",
                "",
                "one\n$\ntwo",
            ),
            (
                false,
                "run\r\none\r\n$ \r\n",
                "two\r\n$ \r\n$ ",
                "one\n$\ntwo",
            ),
            (true, "run\r\none\r\n$ \r\n$ ", "", "one"),
            (
                true,
                "run\r\none\r\n$ \r\n",
                "two\r\n$ \r\n$ ",
                "one\n$\ntwo",
            ),
        ] {
            let pane = cx.update(|window, cx| {
                cx.new(|cx| ssh_history_pane(inference_preferences(), window, cx))
            });
            pane.update(cx, |pane, cx| {
                command_frame(pane, b"$ ", cx);
                pane.send_user_protocol_bytes(b"run\r", cx);
                pane.send_user_protocol_bytes(b"\r", cx);
                if more {
                    pane.send_user_protocol_bytes(b"echo two\r", cx);
                }
                command_frame(pane, first.as_bytes(), cx);
                if !rest.is_empty() {
                    pane.tick(cx);
                    assert!(!pane.command_marks[0].can_copy_output());
                    command_frame(pane, rest.as_bytes(), cx);
                }
                command_frame(pane, if more { b"echo two\r\ntwo\r\n$ " } else { b"" }, cx);
                assert_eq!(pane.command_marks.len(), if more { 2 } else { 1 });
                let terminal = pane.terminal.lock();
                assert_eq!(
                    terminal
                        .try_command_output(&pane.command_marks[0], None)
                        .as_deref(),
                    Some(expected)
                );
                if more {
                    let second = &pane.command_marks[1];
                    assert_eq!(second.copyable_command(), Some("echo two"));
                    assert_eq!(
                        terminal.try_command_output(second, None).as_deref(),
                        Some("two")
                    );
                }
            });
        }
    }

    #[gpui::test]
    fn command_inference_tracks_only_real_enters_in_bracketed_line_paste(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| ssh_history_pane(inference_preferences(), window, cx))
        });
        pane.update(cx, |pane, cx| {
            command_frame(pane, b"\x1b[?2004h$ ", cx);
            pane.paste_text("draft\n", cx);
            command_frame(pane, b"draft\r\n$ ", cx);
            assert!(pane.command_marks.is_empty());

            pane.paste_text_without_broadcast("pwd\r\n", true, cx);
            command_frame(pane, b"pwd\r\n/tmp\r\n$ ", cx);
            pane.paste_text_without_broadcast("echo", true, cx);
            command_frame(pane, b"echo", cx);
            pane.send_user_protocol_bytes(b" ok\r", cx);
            command_frame(pane, b" ok\r\nok\r\n$ ", cx);
            assert_eq!(pane.command_marks.len(), 2);
            let terminal = pane.terminal.lock();
            for (mark, command, output) in [
                (&pane.command_marks[0], "pwd", "/tmp"),
                (&pane.command_marks[1], "echo ok", "ok"),
            ] {
                assert_eq!(mark.copyable_command(), Some(command));
                assert_eq!(
                    terminal.try_command_output(mark, None).as_deref(),
                    Some(output)
                );
            }
        });
    }

    #[gpui::test]
    fn command_inference_excludes_a_right_clock_and_checks_prefixed_cd(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| ssh_history_pane(inference_preferences(), window, cx))
        });
        pane.update(cx, |pane, cx| {
            command_frame(pane, b"(.v) ~$ \x1b[20G12:34\x1b[9G", cx);
            pane.send_user_protocol_bytes(b"\x1b[A\r", cx);
            command_frame(pane, b"cd /; pwd\x1b[20G12:34\r\nmoved\r\n(.v) /$ ", cx);
            let mark = &pane.command_marks[0];
            assert_eq!(mark.copyable_command(), Some("cd /; pwd"));
            assert_eq!(
                pane.terminal
                    .lock()
                    .try_command_output(mark, None)
                    .as_deref(),
                Some("moved")
            );

            command_frame(pane, b"\x1b[20G12:34\x1b[9G", cx);
            pane.send_user_protocol_bytes(b"pwd\r", cx);
            command_frame(pane, b"pwd\x1b[20G12:35\r\n/\r\n(.v) /$ ", cx);
            assert_eq!(pane.command_marks[1].copyable_command(), None);

            // ED0 erases only a suffix of the last output row, retaining its logical head.
            command_frame(pane, b"\x1b[2;3H\x1b[Jnew", cx);
            pane.terminal
                .lock()
                .resize_with_cell_size(30, 8, 8, 16)
                .unwrap();
            command_frame(pane, b"", cx);
            assert!(
                pane.command_marks
                    .iter()
                    .all(|mark| !mark.can_copy_output())
            );
        });
    }

    #[gpui::test]
    fn command_inference_waits_for_ssh_echo_and_adopts_late_protocol_once(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                ssh_history_pane(
                    TerminalUiPreferences {
                        command_marks_enabled: false,
                        command_marks_show_hover_actions: false,
                        command_folding_enabled: false,
                        ssh_client_side_history_fallback: false,
                        ..inference_preferences()
                    },
                    window,
                    cx,
                )
            })
        });
        pane.update(cx, |pane, cx| {
            command_frame(pane, b"\x1b]7;file://host/tmp\x07$ pretend\r\n$ ", cx);
            pane.send_user_protocol_bytes(b"\x1b[A", cx);
            pane.send_user_protocol_bytes(b"\r", cx);
            command_frame(pane, b"pw", cx);
            assert!(pane.command_marks().is_empty());
            command_frame(pane, b"d\r\n/tmp\r\n$", cx);
            assert!(!pane.command_marks[0].is_closed);
            command_frame(pane, b"\r\nstill running", cx);
            assert_eq!(pane.command_marks[0].copyable_command(), Some("pwd"));
            assert!(!pane.command_marks[0].can_copy_output());
            command_frame(pane, b"\r\n$ ", cx);
            let first = pane.command_marks[0].command_id.clone();
            assert_eq!(
                pane.terminal
                    .lock()
                    .try_command_output(&pane.command_marks[0], None)
                    .as_deref(),
                Some("/tmp\n$\nstill running")
            );
            pane.toggle_command_fold(&first, cx);
            assert_eq!(pane.collapsed_command_ids(), [first.clone()].into());
            pane.send_user_protocol_bytes(b"p\t", cx);
            pane.send_user_protocol_bytes(b"\r", cx);
            command_frame(pane, b"pwd\r\n", cx);
            let second = pane.command_marks[1].command_id.clone();
            assert_ne!(first, second);
            assert!(pane.command_facts().is_empty());
            assert!(pane.autosuggest_command_records().is_empty());
            assert!(pane.ai_command_records().is_empty());
            pane.select_command_mark_by_id(Some(second.clone()), cx);
            command_frame(
                pane,
                b"\x1b]133;C;cmdline_url=pwd\x07/real\r\n\x1b]133;D;2\x07",
                cx,
            );
            assert_eq!(pane.command_marks.len(), 2);
            assert_eq!(pane.selected_command_mark_id.as_ref(), Some(&second));
            assert_eq!(pane.mark_by_id(&first).unwrap().exit_code, None);
            let adopted = pane.mark_by_id(&second).unwrap();
            assert_eq!(adopted.exit_code, Some(2));
            assert_eq!(
                pane.terminal
                    .lock()
                    .try_command_output(adopted, None)
                    .as_deref(),
                Some("/real")
            );
            assert_eq!(pane.command_facts().len(), 1);
        });
    }

    #[gpui::test]
    fn command_inference_and_ssh_history_are_independent_with_all_controls_hidden(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        for (infer, history) in [(true, false), (false, true), (true, true), (false, false)] {
            let pane = cx.update(|window, cx| {
                cx.new(|cx| {
                    ssh_history_pane(
                        TerminalUiPreferences {
                            command_marks_enabled: false,
                            command_marks_show_hover_actions: false,
                            command_folding_enabled: false,
                            auto_detect_command_boundaries: infer,
                            ssh_client_side_history_fallback: history,
                            ..Default::default()
                        },
                        window,
                        cx,
                    )
                })
            });
            pane.update(cx, |pane, cx| {
                command_frame(pane, b"$ ", cx);
                pane.send_user_protocol_bytes(b"pwd", cx);
                command_frame(pane, b"pwd", cx);
                pane.send_user_protocol_bytes(b"\r", cx);
                command_frame(pane, b"\r\n/app\r\n$ ", cx);
                let records = pane.history_command_records();
                assert_eq!(
                    records
                        .iter()
                        .map(|r| r.command.as_str())
                        .collect::<Vec<_>>(),
                    if history { vec!["pwd"] } else { vec![] }
                );
                assert_eq!(pane.command_marks.len(), usize::from(infer));
                if infer {
                    let id = pane.command_mark_id_at_absolute_line(1).unwrap();
                    assert_eq!(
                        pane.mark_by_id(&id).unwrap().copyable_command(),
                        Some("pwd")
                    );
                    pane.toggle_command_fold(&id, cx);
                    assert_eq!(pane.collapsed_command_ids(), [id].into());
                }
                assert!(pane.command_facts().is_empty());
                assert!(pane.ai_command_records().is_empty());
            });
        }
    }

    #[gpui::test]
    fn command_inference_excludes_unconfirmed_input_and_clears_pending_submissions(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| ssh_history_pane(inference_preferences(), window, cx))
        });
        pane.update(cx, |pane, cx| {
            command_frame(pane, b"mysql> ", cx);
            pane.send_user_protocol_bytes(b"query\r", cx);
            command_frame(pane, b"query\r\n>>> ", cx);
            pane.send_user_protocol_bytes(b"answer\r", cx);
            command_frame(pane, b"answer\r\nPassword: ", cx);
            pane.send_user_protocol_bytes(b"hidden\r", cx);
            command_frame(pane, b"\r\n$ ", cx);
            pane.send_user_protocol_bytes(b"noecho\r", cx);
            command_frame(pane, b"\r\n$ ", cx);
            pane.send_user_protocol_bytes(b"unechoed\r", cx);
            command_frame(pane, b"unrelated output\r\n$ ", cx);
            pane.send_user_protocol_bytes(b"echo ", cx);
            pane.send_user_protocol_bytes(b"yes\r", cx);
            command_frame(pane, b"echo bad\r\n$ ", cx);
            pane.send_user_protocol_bytes(b" ", cx);
            command_frame(pane, b" ", cx);
            pane.send_user_protocol_bytes(b"private\r", cx);
            command_frame(pane, b"private\r\n$ ", cx);
            pane.send_user_protocol_bytes(b"cancel", cx);
            pane.send_user_protocol_bytes(b"\x03", cx);
            command_frame(pane, b"cancel^C\r\n$ ", cx);
            pane.send_user_protocol_bytes(b"echo \\\r", cx);
            command_frame(pane, b"echo \\\r\n> ", cx);
            pane.send_user_protocol_bytes(b"continued\r", cx);
            command_frame(pane, b"continued\r\ncontinued\r\n\x1b[?1049h$ ", cx);
            pane.send_user_protocol_bytes(b"editor\r", cx);
            command_frame(pane, b"editor\r\n$ \x1b[?1049l$ ", cx);
            pane.send_user_protocol_bytes(b"discard\r", cx);
            let mut preferences = pane.preferences.clone();
            preferences.auto_detect_command_boundaries = false;
            pane.set_preferences(preferences.clone(), cx);
            preferences.auto_detect_command_boundaries = true;
            pane.set_preferences(preferences, cx);
            command_frame(pane, b"discard\r\n$ ", cx);
            pane.send_user_protocol_bytes(b"old\r", cx);
            pane.set_ssh_reconnect_pending(true, cx);
            pane.set_ssh_reconnect_pending(false, cx);
            command_frame(pane, "old\r\nuser@host:/目录$ ".as_bytes(), cx);
            pane.paste_text("echo abcdefghijklmnopqrstuvwxyz", cx);
            pane.send_user_protocol_bytes(b"\r", cx);
            command_frame(
                pane,
                b"echo abcdefghijklmnopqrstuvwxyz\r\nok\r\nuser@host:/tmp$ ",
                cx,
            );
            let marks = pane.command_marks();
            assert_eq!(marks.len(), 1);
            assert_eq!(
                marks[0].copyable_command(),
                Some("echo abcdefghijklmnopqrstuvwxyz")
            );
            assert_eq!(
                pane.terminal
                    .lock()
                    .try_command_output(&marks[0], None)
                    .as_deref(),
                Some("ok")
            );
        });
    }

    #[gpui::test]
    fn ssh_fallback_records_to_host_history_and_inserts_selected_suggestions(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let host = SharedTerminalCommandHistory::from_commands(vec!["journalctl -b".into()]);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                ssh_history_pane(
                    TerminalUiPreferences {
                        auto_detect_command_boundaries: false,
                        command_history: host.clone(),
                        command_marks_enabled: true,
                        ..Default::default()
                    },
                    window,
                    cx,
                )
            })
        });
        pane.update(cx, |pane, cx| {
            pane.terminal.lock().feed_recording_output(b"$ journal");
            pane.snapshot = pane.terminal.lock().snapshot();
            pane.send_user_protocol_bytes(b"journal", cx);
            assert!(pane.terminal_autosuggest_candidates().is_empty());
            pane.send_user_protocol_bytes(b"\r", cx);
            assert!(pane.autosuggest_command_records().is_empty());

            let mut preferences = pane.preferences.clone();
            preferences.ssh_client_side_history_fallback = true;
            pane.set_preferences(preferences, cx);
            let command = "journalctl -u sshd --since today";
            pane.terminal
                .lock()
                .feed_recording_output(b"\r\nuser@host:~$ ");
            pane.send_user_protocol_bytes(command.as_bytes(), cx);
            pane.terminal
                .lock()
                .feed_recording_output(command.as_bytes());
            pane.send_user_protocol_bytes(b"\r", cx);
            assert_eq!(
                host.records()
                    .iter()
                    .map(|r| r.command.as_str())
                    .collect::<Vec<_>>(),
                ["journalctl -b", command]
            );
            assert!(pane.command_marks().is_empty());
            assert!(pane.command_facts().is_empty());
            assert!(pane.ai_command_records().is_empty());
            assert_eq!(
                pane.autosuggest_command_records()
                    .iter()
                    .map(|r| r.command.as_str())
                    .collect::<Vec<_>>(),
                [command]
            );

            pane.terminal
                .lock()
                .feed_recording_output(b"\r\n$ journalctl -u");
            pane.snapshot = pane.terminal.lock().snapshot();
            pane.send_user_protocol_bytes(b"journalctl -u", cx);
            assert_eq!(
                pane.terminal_autosuggest_candidates()
                    .iter()
                    .map(|c| c.command.as_str())
                    .collect::<Vec<_>>(),
                [command]
            );
            for key in ["alt-down", "enter"] {
                assert!(
                    pane.handle_terminal_autosuggest_key(&gpui::Keystroke::parse(key).unwrap(), cx)
                );
            }
            assert_eq!(pane.autosuggest_input_state().value, command);

            pane.terminal
                .lock()
                .feed_recording_output(b"\x1b]133;C\x07\r\nwaiting");
            pane.tick(cx);
            pane.send_user_protocol_bytes(b"waiting\r", cx);
            pane.terminal
                .lock()
                .feed_recording_output(b"\x1b]133;A\x07$ \x1b]133;B\x07");
            pane.tick(cx);
            pane.send_user_protocol_bytes(b"pwd\r", cx);
            assert_eq!(
                host.records()
                    .iter()
                    .map(|r| r.command.as_str())
                    .collect::<Vec<_>>(),
                ["journalctl -b", command, "pwd"]
            );
        });
    }

    #[gpui::test]
    fn ssh_fallback_drops_private_unechoed_and_alternate_screen_input(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                ssh_history_pane(
                    TerminalUiPreferences {
                        ssh_client_side_history_fallback: true,
                        ..Default::default()
                    },
                    window,
                    cx,
                )
            })
        });
        pane.update(cx, |pane, cx| {
            for (screen, input) in [
                ("$  private command", " private command"),
                ("$ old hidden-answer\r\n$ ", "hidden-answer"),
                ("Password: sample", "sample"),
                ("Passphrase for key: test", "test"),
                ("Enter PIN:\r\n1234", "1234"),
                ("OTP: 123456", "123456"),
                ("\x1b[?1049hfullscreen", "fullscreen"),
            ] {
                pane.terminal.lock().feed_recording_output(b"\r\n");
                pane.terminal
                    .lock()
                    .feed_recording_output(screen.as_bytes());
                pane.send_user_protocol_bytes(input.as_bytes(), cx);
                pane.send_user_protocol_bytes(b"\r", cx);
                assert!(pane.history_command_records().is_empty(), "{screen:?}");
                assert!(pane.autosuggest_command_records().is_empty(), "{screen:?}");
            }
            pane.terminal
                .lock()
                .feed_recording_output(b"\x1b[?1049l\r\n$ whoami");
            pane.send_user_protocol_bytes(b"whoami\r", cx);
            assert_eq!(
                pane.history_command_records()
                    .iter()
                    .map(|r| r.command.as_str())
                    .collect::<Vec<_>>(),
                ["whoami"]
            );
        });
    }

    #[test]
    fn autosuggest_fill_preserves_prefixes_and_replaces_fuzzy_queries_without_executing() {
        for (query, candidate, expected) in [
            ("git", "git status", b" status".as_slice()),
            ("gts", "git status", b"\x08\x08\x08git status".as_slice()),
            ("设置", "echo 设置", "\u{8}\u{8}echo 设置".as_bytes()),
            ("e\u{301}", "echo", b"\x08\x08echo".as_slice()),
        ] {
            let state = TerminalAutosuggestInputState {
                value: query.into(),
                cursor_index: query.len(),
                is_cursor_at_end: true,
            };
            let bytes =
                terminal_autosuggest_edit_bytes(&state, candidate, false, TermMode::empty())
                    .unwrap();
            assert_eq!(bytes.as_slice(), expected);
            let mut tracker = super::super::TerminalInputTracker::default();
            tracker.apply_bytes(query.as_bytes());
            assert_eq!(tracker.apply_bytes(&bytes), None);
            assert_eq!(tracker.state().value, candidate);
            let execute =
                terminal_autosuggest_edit_bytes(&state, candidate, true, TermMode::empty())
                    .unwrap();
            tracker.reset();
            tracker.apply_bytes(query.as_bytes());
            assert_eq!(tracker.apply_bytes(&execute).as_deref(), Some(candidate));
        }
        let mid_line = TerminalAutosuggestInputState {
            value: "gts".into(),
            cursor_index: 1,
            is_cursor_at_end: false,
        };
        assert!(
            terminal_autosuggest_edit_bytes(&mid_line, "git status", true, TermMode::empty())
                .is_none()
        );
    }

    #[gpui::test]
    fn host_clear_recovers_the_whole_wrapped_history_entry_before_accepting_a_suggestion(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                ssh_history_pane(
                    TerminalUiPreferences {
                        command_history: SharedTerminalCommandHistory::from_commands(vec![
                            "git status".into(),
                            "echo 123456789012345678 git branch".into(),
                        ]),
                        ..Default::default()
                    },
                    window,
                    cx,
                )
            })
        });
        pane.update(cx, |pane, cx| {
            command_frame(pane, b"old\r\n\x1b]133;A\x07$ \x1b]133;B\x07", cx);
            // The redraw reaches the pane after the user has pressed Up.
            pane.terminal
                .lock()
                .feed_recording_output(b"\r\x1b]133;A\x07$ \x1b]133;B\x07");
            pane.clear_buffer(cx);
            pane.observe_autosuggest_input_bytes(b"\x1b[A", cx);
            // In 24 columns the old input position now points at just "git".
            {
                let mut terminal = pane.terminal.lock();
                terminal.feed_recording_output(b"echo 123456789012345678 git");
                pane.snapshot = terminal.snapshot();
            }
            pane.recover_terminal_autosuggest_input();
            assert!(pane.terminal_autosuggest_candidates().is_empty());
            pane.tick(cx);
            pane.recover_terminal_autosuggest_input();
            assert_eq!(
                pane.input_tracker.state().value,
                "echo 123456789012345678 git"
            );

            let attempted = Arc::new(std::sync::Mutex::new(Vec::new()));
            let writes = attempted.clone();
            pane.set_plugin_input_interceptor(Some(Arc::new(move |bytes, _| {
                writes.lock().unwrap().push(bytes.to_vec());
                super::super::TerminalInputInterceptorResult::Suppress
            })));
            for key in ["alt-down", "enter"] {
                assert!(
                    pane.handle_terminal_autosuggest_key(&gpui::Keystroke::parse(key).unwrap(), cx)
                );
            }
            assert_eq!(*attempted.lock().unwrap(), [b" branch\r".to_vec()]);
        });
    }

    #[gpui::test]
    fn host_clear_rejects_queued_marks_and_reflows_without_losing_command_facts(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane =
            cx.update(|window, cx| cx.new(|cx| ssh_history_pane(Default::default(), window, cx)));
        pane.update(cx, |pane, cx| {
            {
                let mut terminal = pane.terminal.lock();
                terminal.feed_recording_output(
                    b"\x1b]133;A\x07$ \x1b]133;B\x07first\r\n\x1b]133;C\x07a\r\n\
                      \x1b]133;D;3\x07\x1b]133;A\x07$ \x1b]133;B\x07",
                );
                terminal.resize_with_cell_size(28, 8, 8, 16).unwrap();
            }
            pane.clear_buffer(cx);
            pane.terminal.lock().feed_recording_output(
                b"second\r\n\x1b]133;C\x07b\r\n\x1b]133;D;4\x07\x1b]133;A\x07$ \x1b]133;B\x07",
            );
            // The first acknowledgement is queued. The next two clears coalesce.
            pane.clear_buffer(cx);
            pane.clear_buffer(cx);
            let id = pane
                .begin_command_mark(
                    "echo 1",
                    oxideterm_terminal::TerminalCommandMarkDetectionSource::CommandBar,
                    cx,
                )
                .unwrap();
            pane.tick(cx);
            assert_eq!(pane.command_marks().len(), 1);
            assert_eq!(
                pane.ai_command_status(&id),
                Some(crate::TerminalCommandFactStatus::Open)
            );
            command_frame(pane, b"echo 1\r\n\x1b]133;C\x071\r\n\x1b]133;D;0\x07", cx);
            assert_eq!(pane.command_mark_id_at_absolute_line(0), Some(id));
            assert_eq!(pane.command_marks().len(), 1);
            let facts = pane.command_facts();
            let mut results = facts
                .iter()
                .map(|f| (f.command.as_deref(), f.exit_code))
                .collect::<Vec<_>>();
            results.sort_unstable();
            assert_eq!(
                results,
                [
                    (Some("echo 1"), Some(0)),
                    (Some("first"), Some(3)),
                    (Some("second"), Some(4)),
                ]
            );
        });
    }

    #[gpui::test]
    fn host_clear_before_tmux_focus_delivery_spares_the_previous_shell(cx: &mut TestAppContext) {
        use oxideterm_terminal::TerminalCommandMarkDetectionSource;

        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane =
            cx.update(|window, cx| cx.new(|cx| ssh_history_pane(Default::default(), window, cx)));
        pane.update(cx, |pane, cx| {
            // The backend has returned to the outer shell, but the UI still shows a tmux pane.
            pane.handle_terminal_event(TerminalEvent::TmuxFocus(42), cx);
            let id = pane
                .begin_command_mark("run", TerminalCommandMarkDetectionSource::Ai, cx)
                .unwrap();
            pane.clear_buffer(cx);
            pane.handle_terminal_event(TerminalEvent::TmuxFocus(0), cx);
            command_frame(pane, b"\x1b]133;A\x07$ \x1b]133;B\x07", cx);
            pane.handle_terminal_event(TerminalEvent::TmuxFocus(42), cx);
            assert_eq!(
                pane.command_marks()
                    .into_iter()
                    .map(|mark| mark.command_id)
                    .collect::<Vec<_>>(),
                [id]
            );
        });
    }

    #[gpui::test]
    fn queued_execution_before_clear_cannot_close_a_newer_ai_submission(cx: &mut TestAppContext) {
        use crate::TerminalCommandFactStatus;
        use oxideterm_terminal::TerminalCommandMarkDetectionSource;

        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane =
            cx.update(|window, cx| cx.new(|cx| ssh_history_pane(Default::default(), window, cx)));
        pane.update(cx, |pane, cx| {
            command_frame(pane, b"\x1b]133;A\x07$ \x1b]133;B\x07", cx);
            pane.terminal.lock().feed_recording_output(
                b"old\r\n\x1b]133;C\x07\x1b]133;D;3\x07\x1b]133;A\x07$ \x1b]133;B\x07",
            );
            let id = pane.begin_command_mark("run", TerminalCommandMarkDetectionSource::Ai, cx).unwrap();
            pane.terminal.lock().feed_recording_output(b"run\r\n\x1b]133;C\x07working\r\n");
            pane.clear_buffer(cx);
            command_frame(pane, b"tail\r\n", cx);
            assert_eq!(pane.ai_command_status(&id), Some(TerminalCommandFactStatus::Open));
            command_frame(pane, b"\x1b]133;D;7\x07", cx);
            let facts = pane.command_facts();
            assert_eq!(facts.len(), 2);
            let run = facts.iter().find(|fact| fact.client_mark_id == id).unwrap();
            assert_eq!(run.exit_code, Some(7));
            assert_eq!(run.closed_by, Some(oxideterm_terminal::TerminalCommandMarkClosedBy::ShellIntegration));
            assert!(facts.iter().any(|fact| fact.command.as_deref() == Some("old") && fact.exit_code == Some(3)));
        });
    }

    #[gpui::test]
    fn host_clear_finishes_the_original_submission_without_a_visual_mark(cx: &mut TestAppContext) {
        use crate::TerminalCommandFactStatus;
        use oxideterm_terminal::{
            ShellIntegrationLifecycleState, TerminalCommandMarkDetectionSource,
        };

        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        for queued in [false, true] {
            let pane = cx
                .update(|window, cx| cx.new(|cx| ssh_history_pane(Default::default(), window, cx)));
            pane.update(cx, |pane, cx| {
                command_frame(pane, b"\x1b]133;A\x07$ \x1b]133;B\x07", cx);
                let id = pane
                    .begin_command_mark("run", TerminalCommandMarkDetectionSource::Ai, cx)
                    .unwrap();
                pane.terminal
                    .lock()
                    .feed_recording_output(b"run\r\n\x1b]133;C\x07working\r\n");
                if !queued {
                    pane.tick(cx);
                    assert_eq!(pane.command_mark_id_at_absolute_line(0), Some(id.clone()));
                }
                pane.clear_buffer(cx);
                command_frame(pane, b"tail\r\n", cx);
                assert_eq!(
                    pane.ai_command_status(&id),
                    Some(TerminalCommandFactStatus::Open)
                );
                assert!(pane.command_marks().is_empty());
                command_frame(pane, b"\x1b]133;D;7\x07", cx);
                assert_eq!(
                    pane.shell_integration_status().state,
                    ShellIntegrationLifecycleState::Closed
                );
                assert!(pane.command_marks().is_empty());
                let facts = pane.command_facts();
                let [fact] = facts.as_slice() else {
                    panic!("expected one command fact")
                };
                assert_eq!(fact.client_mark_id, id);
                assert_eq!(fact.status, TerminalCommandFactStatus::Closed);
                assert_eq!(fact.exit_code, Some(7));
                assert_eq!(fact.end_global_line, None);
            });
        }
    }

    #[gpui::test]
    fn history_suggestions_recover_after_navigation_without_stale_execution(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            let mut preferences = TerminalUiPreferences::default();
            preferences.command_history = SharedTerminalCommandHistory::from_commands(vec![
                "ls -la".to_string(),
                "git status".into(),
            ]);
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    preferences,
                    window,
                    cx,
                )
                .expect("test terminal pane")
            })
        });

        pane.update(cx, |pane, cx| {
            pane.test_accepts_input = true;
            pane.snapshot.lines[pane.snapshot.cursor_row].active_input = true;
            pane.autosuggest_prompt_active = true;
            pane.observe_autosuggest_input_bytes(b"ls", cx);

            assert!(
                pane.handle_terminal_autosuggest_key(
                    &gpui::Keystroke::parse("alt-down").unwrap(),
                    cx,
                )
            );
            assert_eq!(pane.autosuggest_selected_index, Some(0));

            assert!(
                !pane.handle_terminal_autosuggest_key(&gpui::Keystroke::parse("up").unwrap(), cx)
            );
            assert_eq!(pane.autosuggest_selected_index, None);
            assert_eq!(pane.autosuggest_dismissed_query.as_deref(), Some("ls"));
            pane.handle_terminal_event(
                TerminalEvent::ShellIntegration(oxideterm_terminal::ShellIntegrationEvent {
                    kind: oxideterm_terminal::ShellIntegrationEventKind::CommandStart,
                    source: oxideterm_terminal::ShellIntegrationSource::Osc133,
                    line: 0,
                    col: 2,
                    sequence: "B".into(),
                    raw: "133;B".into(),
                    command: None,
                    exit_code: None,
                }),
                cx,
            );
            pane.observe_autosuggest_input_bytes(b"\x1b[A\x15git", cx);
            assert!(pane.input_tracker.tracked_state().is_none());
            pane.terminal.lock().feed_recording_output(b"$ gi");
            let snapshot = pane.terminal.lock().snapshot();
            pane.snapshot = pane.stamp_snapshot(snapshot);
            pane.recover_terminal_autosuggest_input();
            assert_eq!(pane.input_tracker.state().value, "gi");
            pane.terminal.lock().feed_recording_output(b"t");
            let snapshot = pane.terminal.lock().snapshot();
            pane.snapshot = pane.stamp_snapshot(snapshot);
            pane.recover_terminal_autosuggest_input();
            assert_eq!(pane.input_tracker.state().value, "git");
            assert!(
                pane.input_tracker.tracked_state().is_none(),
                "screen recovery must not authorize unrelated command editing"
            );
            assert_eq!(
                pane.terminal_autosuggest_candidates()
                    .iter()
                    .map(|c| c.command.as_str())
                    .collect::<Vec<_>>(),
                vec!["git status"]
            );
            assert_eq!(pane.autosuggest_selected_index, None);
            assert!(
                !pane
                    .handle_terminal_autosuggest_key(&gpui::Keystroke::parse("enter").unwrap(), cx)
            );

            let attempted = Arc::new(std::sync::Mutex::new(Vec::<Vec<u8>>::new()));
            let writes = attempted.clone();
            pane.set_plugin_input_interceptor(Some(Arc::new(move |bytes, _session_id| {
                writes.lock().unwrap().push(bytes.to_vec());
                super::super::TerminalInputInterceptorResult::Suppress
            })));
            assert!(
                pane.handle_terminal_autosuggest_key(
                    &gpui::Keystroke::parse("alt-down").unwrap(),
                    cx
                )
            );
            pane.recover_terminal_autosuggest_input();
            assert_eq!(pane.autosuggest_selected_index, Some(0));
            // The live emulator has a newer line than the selected suggestion's snapshot.
            pane.terminal
                .lock()
                .feed_recording_output(b"\r\x1b[2K$ echo safe");
            assert!(
                pane.handle_terminal_autosuggest_key(&gpui::Keystroke::parse("enter").unwrap(), cx)
            );
            assert!(
                attempted.lock().unwrap().is_empty(),
                "stale selection must send neither replacement nor Enter"
            );

            pane.terminal
                .lock()
                .feed_recording_output(b"\r\x1b[2K$ git");
            assert!(
                pane.handle_terminal_autosuggest_key(
                    &gpui::Keystroke::parse("alt-down").unwrap(),
                    cx
                )
            );
            assert!(
                pane.handle_terminal_autosuggest_key(&gpui::Keystroke::parse("enter").unwrap(), cx)
            );
            assert_eq!(*attempted.lock().unwrap(), vec![b" status\r".to_vec()]);

            pane.observe_autosuggest_input_bytes(b" status", cx);
            pane.terminal.lock().feed_recording_output(b" st");
            let snapshot = pane.terminal.lock().snapshot();
            pane.snapshot = pane.stamp_snapshot(snapshot);
            pane.recover_terminal_autosuggest_input();
            assert_eq!(
                pane.input_tracker.state().value,
                "git status",
                "partial echo must not overwrite newer user input"
            );
            assert!(!pane.fill_terminal_autosuggest_command("git status --short", true, cx));
            assert_eq!(*attempted.lock().unwrap(), vec![b" status\r".to_vec()]);

            // Search/completion interfaces are not a shell command buffer, even on the same row.
            for sequence in [b"\x12git".as_slice(), b"\tgit".as_slice()] {
                pane.input_tracker.reset();
                pane.observe_autosuggest_input_bytes(sequence, cx);
                pane.recover_terminal_autosuggest_input();
                assert!(pane.input_tracker.tracked_state().is_none());
            }
            pane.observe_autosuggest_input_bytes(b"\x03git", cx);
            assert_eq!(pane.input_tracker.tracked_state().unwrap().value, "git");
        });
    }

    #[gpui::test]
    fn autosuggest_selection_uses_only_configured_keys_and_requires_candidates(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.set_global(TerminalKeybindings {
                bindings: vec![
                    (
                        gpui::KeyBinding::new("up", gpui::NoAction {}, None),
                        TerminalShortcut::SuggestPrevious,
                    ),
                    (
                        gpui::KeyBinding::new("ctrl-n", gpui::NoAction {}, None),
                        TerminalShortcut::SuggestNext,
                    ),
                ],
                normalize: |key| Some(key.clone()),
            });
            let mut preferences = TerminalUiPreferences::default();
            preferences.command_history = SharedTerminalCommandHistory::from_commands(vec![
                "git status".into(),
                "git diff".into(),
            ]);
            cx.new(|cx| {
                TerminalPane::new_recording_playback(40, 2, preferences, window, cx).unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            pane.test_accepts_input = true;
            pane.autosuggest_prompt_active = true;
            pane.snapshot.lines[0].active_input = true;
            assert!(
                !pane.handle_terminal_autosuggest_key(&gpui::Keystroke::parse("up").unwrap(), cx)
            );
            pane.observe_autosuggest_input_bytes(b"git", cx);
            assert!(
                !pane.handle_terminal_autosuggest_key(
                    &gpui::Keystroke::parse("alt-down").unwrap(),
                    cx
                )
            );
            assert!(
                pane.handle_terminal_autosuggest_key(
                    &gpui::Keystroke::parse("ctrl-n").unwrap(),
                    cx
                )
            );
            assert_eq!(pane.autosuggest_selected_index, Some(0));
            assert!(
                pane.handle_terminal_autosuggest_key(&gpui::Keystroke::parse("up").unwrap(), cx)
            );
            assert_eq!(pane.autosuggest_selected_index, Some(1));
            cx.global_mut::<TerminalKeybindings>().bindings.clear();
            assert!(
                !pane.handle_terminal_autosuggest_key(
                    &gpui::Keystroke::parse("alt-up").unwrap(),
                    cx
                )
            );
        });
    }

    #[gpui::test]
    fn prompt_recovery_preserves_unicode_and_rejects_ambiguous_cursor_positions(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    12,
                    3,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        pane.update(cx, |pane, _| {
            for (output, expected) in [
                ("$ ", Some("")),
                ("$ abcd", Some("abcd")),
                ("$ 设置", Some("设置")),
                ("$ e\u{301}", Some("e\u{301}")),
                ("$ abcdefghijkl", Some("abcdefghijkl")),
                ("$ abc\u{1b}[D", None),
                ("$ abc\u{1b}[5D", None),
                ("$ abc\u{1b}[?25l", None),
                ("$ abc\u{1b}[2;1H", None),
                ("$ 123456789设置", Some("123456789设置")),
            ] {
                let mut terminal = pane.terminal.lock();
                terminal.feed_recording_output(b"\x1b[?25h\x1b[2J\x1b[3J\x1b[H");
                terminal.feed_recording_output(output.as_bytes());
                let snapshot = terminal.snapshot();
                let recovered = terminal_prompt_input(
                    &snapshot,
                    oxideterm_terminal::TerminalCommandPosition { line: 0, column: 2 },
                );
                assert_eq!(
                    recovered.as_ref().map(|text| text.as_str()),
                    expected,
                    "{output:?}: cursor=({}, {}), history={}, shape={:?}, active={:?}",
                    snapshot.cursor_row,
                    snapshot.cursor_col,
                    snapshot.scrollback_lines,
                    snapshot.cursor_shape,
                    snapshot
                        .lines
                        .iter()
                        .map(|row| row.active_input)
                        .collect::<Vec<_>>()
                );
            }
        });
    }

    #[gpui::test]
    fn word_shortcuts_send_shell_movement_but_preserve_application_keys(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.set_global(TerminalKeybindings {
                bindings: vec![
                    (
                        gpui::KeyBinding::new("alt-left", gpui::NoAction {}, None),
                        TerminalShortcut::WordBackward,
                    ),
                    (
                        gpui::KeyBinding::new("alt-right", gpui::NoAction {}, None),
                        TerminalShortcut::WordForward,
                    ),
                ],
                normalize: |key| Some(key.clone()),
            });
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    20,
                    2,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        let delivered = Rc::new(std::cell::RefCell::new(Vec::new()));
        let output = delivered.clone();
        pane.update(cx, |pane, cx| {
            pane.test_accepts_input = true;
            pane.set_input_broadcaster(Some(Rc::new(move |_, bytes, _| {
                output.borrow_mut().push(bytes.to_vec());
            })));
            let event = |key, is_held| KeyDownEvent {
                keystroke: gpui::Keystroke::parse(key).unwrap(),
                is_held,
                prefer_character_input: false,
            };
            pane.handle_key(&event("alt-left", false), cx);
            pane.handle_key(&event("alt-right", true), cx);
            for (enter, exit) in [
                (b"\x1b[?1049h".as_slice(), b"\x1b[?1049l".as_slice()),
                (b"\x1b[?1h".as_slice(), b"\x1b[?1l".as_slice()),
                (b"\x1b[>1u".as_slice(), b"\x1b[<u".as_slice()),
            ] {
                pane.terminal.lock().feed_recording_output(enter);
                pane.handle_key(&event("alt-left", false), cx);
                pane.handle_key(&event("alt-right", false), cx);
                pane.terminal.lock().feed_recording_output(exit);
            }
            pane.handle_key(&event("alt-left", true), cx);
            cx.set_global(TerminalKeybindings {
                bindings: Vec::new(),
                normalize: |key| Some(key.clone()),
            });
            pane.handle_key(&event("alt-right", false), cx);
        });
        assert_eq!(
            delivered.borrow().as_slice(),
            [
                b"\x1bb".to_vec(),
                b"\x1bf".to_vec(),
                b"\x1b[1;3D".to_vec(),
                b"\x1b[1;3C".to_vec(),
                b"\x1bb".to_vec(),
                b"\x1bf".to_vec(),
                b"\x1b[1;3D".to_vec(),
                b"\x1b[1;3C".to_vec(),
                b"\x1bb".to_vec(),
                b"\x1b[1;3C".to_vec(),
            ]
        );
    }

    #[gpui::test]
    fn configured_terminal_keybindings_scroll_select_and_copy_retained_text(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.set_global(TerminalKeybindings {
                bindings: vec![
                    (
                        gpui::KeyBinding::new("ctrl-u", gpui::NoAction {}, None),
                        TerminalShortcut::Top,
                    ),
                    (
                        gpui::KeyBinding::new("ctrl-alt-shift-a", gpui::NoAction {}, None),
                        TerminalShortcut::SelectAll,
                    ),
                    (
                        gpui::KeyBinding::new("ctrl-alt-shift-c", gpui::NoAction {}, None),
                        TerminalShortcut::CopyAll,
                    ),
                ],
                normalize: |key| Some(key.clone()),
            });
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    20,
                    2,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        let event = |key| KeyDownEvent {
            keystroke: gpui::Keystroke::parse(key).unwrap(),
            is_held: false,
            prefer_character_input: false,
        };
        pane.update(cx, |pane, cx| {
            pane.terminal
                .lock()
                .feed_recording_output(b"zero\r\none-1234567890123456two\r\nthree");
            let snapshot = pane.terminal.lock().snapshot();
            pane.snapshot = pane.stamp_snapshot(snapshot);
            pane.handle_key(&event("shift-home"), cx);
            assert_eq!(pane.snapshot.display_offset, 0);
            pane.handle_key(&event("ctrl-u"), cx);
            assert_eq!(pane.snapshot.display_offset, 2);
            assert_eq!(
                pane.visible_text_snapshot()
                    .lines()
                    .next()
                    .unwrap()
                    .trim_end(),
                "zero"
            );
            let expected = "zero\none-1234567890123456two\nthree";
            for (key, text) in [("ctrl-alt-shift-a", "Ą"), ("ctrl-alt-shift-c", "{")] {
                let mut printable = event(key);
                printable.keystroke.key_char = Some(text.into());
                assert!(!pane.handle_key(&printable, cx));
            }
            pane.handle_key(&event("ctrl-alt-shift-c"), cx);
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some(expected)
            );
            assert!(pane.selection.is_none());
            let selection = TerminalSelection {
                anchor: TerminalGridPoint { line: -2, col: 0 },
                head: TerminalGridPoint { line: -2, col: 3 },
                mode: TerminalSelectionMode::Simple,
            };
            pane.set_selection(Some(selection));
            pane.set_long_line_view(true, cx);
            assert!(pane.long_line_view_active());
            cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
            pane.handle_key(&event("ctrl-alt-shift-c"), cx);
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().as_deref(),
                Some(expected)
            );
            assert_eq!(pane.selection, Some(selection));
            assert_eq!(pane.terminal.lock().snapshot().display_offset, 2);
            pane.settings.copy_on_select = true;
            cx.write_to_clipboard(ClipboardItem::new_string("pending".into()));
            pane.copy_selection_after_select_if_configured(cx);
            pane.handle_key(&event("ctrl-alt-shift-a"), cx);
            assert_eq!(pane.selected_text_snapshot().as_deref(), Some(expected));
            assert_eq!(pane.snapshot.display_offset, 2);
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(150));
        cx.run_until_parked();
        pane.update(cx, |pane, cx| {
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().as_deref(),
                Some("pending")
            );
            pane.copy_to_clipboard(cx);
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().as_deref(),
                Some("zero\none-1234567890123456two\nthree")
            );
            pane.set_long_line_view(false, cx);
            pane.apply_scroll_action(TerminalScrollAction::Bottom, cx);
            cx.set_global(TerminalKeybindings {
                bindings: Vec::new(),
                normalize: |key| Some(key.clone()),
            });
            pane.handle_key(&event("ctrl-u"), cx);
            assert_eq!(pane.snapshot.display_offset, 0);
            pane.terminal
                .lock()
                .feed_recording_output(b"\x1b[?1049h\x1b[Halt\r\nonly");
            pane.copy_all(cx);
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().as_deref(),
                Some("alt\nonly")
            );
        });
    }

    #[gpui::test]
    fn search_reset_cancels_pending_work_and_clears_invalid_patterns(cx: &mut TestAppContext) {
        let (pane, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_recording_playback(20, 3, Default::default(), window, cx).unwrap()
        });
        pane.update(cx, |pane, cx| {
            pane.feed_recording_output(b"needle", cx);
            pane.set_search_query(Some("needle".into()), None, cx);
            pane.reset_recording_playback(20, 3, cx);
        });
        cx.run_until_parked();
        cx.executor().advance_clock(TERMINAL_SEARCH_DEBOUNCE);
        cx.run_until_parked();
        pane.update(cx, |pane, cx| {
            assert_eq!(pane.search_status().query, None);
            assert_eq!(pane.current_search_matches().as_ref(), &[]);
            pane.set_search_query_with_options(
                Some("[".into()),
                oxideterm_terminal::TerminalSearchOptions {
                    regex: true,
                    ..Default::default()
                },
                None,
                cx,
            );
            assert!(pane.search_status().invalid_regex);
            pane.clear_buffer(cx);
            assert_eq!(pane.search_status().query, None);
            assert!(!pane.search_status().invalid_regex);
            pane.feed_recording_output(b"needle", cx);
            pane.set_search_query(Some("needle".into()), None, cx);
        });
        cx.run_until_parked();
        cx.executor().advance_clock(TERMINAL_SEARCH_DEBOUNCE);
        cx.run_until_parked();
        pane.read_with(cx, |pane, _| {
            assert_eq!(
                pane.current_search_matches()
                    .iter()
                    .map(|hit| (hit.line, hit.start_col, hit.end_col))
                    .collect::<Vec<_>>(),
                vec![(0, 0, 6)]
            );
        });
    }

    #[gpui::test]
    fn search_highlights_survive_scroll_event_drain(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(20, 3, Default::default(), window, cx).unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            pane.feed_recording_output(b"hit\r\none\r\ntwo\r\nhit\r\nlast", cx);
            let snapshot = pane.terminal.lock().snapshot();
            pane.snapshot = pane.stamp_snapshot(snapshot);
            pane.set_search_query(Some("hit".into()), None, cx);
        });
        cx.run_until_parked();
        cx.executor().advance_clock(TERMINAL_SEARCH_DEBOUNCE);
        cx.run_until_parked();
        pane.update(cx, |pane, cx| {
            let hits = |pane: &TerminalPane| {
                pane.current_search_matches()
                    .iter()
                    .map(|hit| (hit.line, hit.start_col, hit.end_col))
                    .collect::<Vec<_>>()
            };
            assert_eq!(hits(pane), vec![(-2, 0, 3), (1, 0, 3)]);
            let generation = pane
                .search_generation
                .load(std::sync::atomic::Ordering::Acquire);
            for action in [TerminalScrollAction::LineUp, TerminalScrollAction::LineDown] {
                pane.apply_scroll_action(action, cx);
                // Consume the real cursor event emitted by Term::scroll_display before
                // allowing a debounce timer to hide an erroneous cache invalidation.
                pane.tick(cx);
                assert_eq!(hits(pane), vec![(-2, 0, 3), (1, 0, 3)]);
                assert_eq!(
                    pane.search_generation
                        .load(std::sync::atomic::Ordering::Acquire),
                    generation
                );
            }
            pane.feed_recording_output(b"\rhit!", cx);
        });
        cx.run_until_parked();
        cx.executor().advance_clock(TERMINAL_SEARCH_DEBOUNCE);
        cx.run_until_parked();
        pane.read_with(cx, |pane, _| {
            assert_eq!(
                pane.current_search_matches()
                    .iter()
                    .map(|hit| (hit.line, hit.start_col, hit.end_col))
                    .collect::<Vec<_>>(),
                vec![(-2, 0, 3), (1, 0, 3), (2, 0, 3)]
            );
        });
    }

    #[gpui::test]
    fn overlay_scrollbar_hides_after_scroll_and_preserves_drag(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(20, 3, Default::default(), window, cx).unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            pane.bounds = Some(gpui::Bounds::new(
                point(px(0.0), px(0.0)),
                gpui::size(px(200.0), px(100.0)),
            ));
            let snapshot = {
                let mut terminal = pane.terminal.lock();
                terminal.feed_recording_output(b"0\r\n1\r\n2\r\n3\r\n4\r\n5");
                terminal.snapshot()
            };
            pane.snapshot = pane.stamp_snapshot(snapshot);
            assert!(!pane.scrollbar_visible);
            pane.apply_scroll_action(TerminalScrollAction::LineUp, cx);
            assert_eq!(pane.snapshot.display_offset, 1);
            assert!(pane.scrollbar_visible);
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(600));
        pane.update(cx, |pane, cx| {
            pane.handle_scroll(
                &ScrollEvent {
                    delta: ScrollDelta::Lines(point(0.0, -1.0)),
                    ..Default::default()
                },
                cx,
            );
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(600));
        cx.run_until_parked();
        pane.update(cx, |pane, cx| {
            assert!(pane.scrollbar_visible, "new scrolling extends visibility");
            let geometry = pane.scrollbar_geometry().unwrap();
            pane.handle_mouse_down(
                &MouseDownEvent {
                    position: point(geometry.x + px(2.0), geometry.y + geometry.top + px(2.0)),
                    button: MouseButton::Left,
                    ..Default::default()
                },
                cx,
            );
            assert!(pane.scrollbar_drag.is_some());
        });
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        pane.update(cx, |pane, cx| {
            assert!(pane.scrollbar_visible, "a held thumb must remain visible");
            pane.handle_mouse_up(
                &MouseUpEvent {
                    button: MouseButton::Left,
                    ..Default::default()
                },
                cx,
            );
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        pane.update(cx, |pane, cx| {
            assert!(!pane.scrollbar_visible);
            let geometry = pane.scrollbar_geometry().unwrap();
            pane.handle_mouse_down(
                &MouseDownEvent {
                    position: point(geometry.x + px(2.0), geometry.y + geometry.top + px(2.0)),
                    button: MouseButton::Left,
                    ..Default::default()
                },
                cx,
            );
            assert!(
                pane.scrollbar_drag.is_none(),
                "hidden overlays must not intercept text clicks"
            );
            pane.handle_mouse_up(&MouseUpEvent::default(), cx);
            // Approach from outside the old narrow thumb, after it has disappeared.
            pane.handle_mouse_move(
                &MouseMoveEvent {
                    position: point(geometry.x - px(6.0), geometry.y + geometry.top + px(2.0)),
                    ..Default::default()
                },
                cx,
            );
            assert!(pane.scrollbar_hovered && pane.scrollbar_visible);
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(2));
        cx.run_until_parked();
        pane.update(cx, |pane, cx| {
            assert!(
                pane.scrollbar_visible,
                "hover must outlast the hide deadline"
            );
            let geometry = pane.scrollbar_geometry().unwrap();
            let position = point(geometry.x - px(6.0), geometry.y + geometry.top + px(2.0));
            let offset = pane.snapshot.display_offset;
            pane.handle_mouse_down(
                &MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    ..Default::default()
                },
                cx,
            );
            assert_eq!(pane.scrollbar_drag.unwrap().thumb_offset_y, px(2.0));
            assert_eq!(
                pane.snapshot.display_offset, offset,
                "wide hit area must not recenter the thumb"
            );
            pane.handle_mouse_move(
                &MouseMoveEvent {
                    position: point(position.x, geometry.y + geometry.track_height),
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                },
                cx,
            );
            assert_eq!(pane.snapshot.display_offset, 0);
            pane.handle_mouse_up(
                &MouseUpEvent {
                    position,
                    ..Default::default()
                },
                cx,
            );
            pane.handle_mouse_move(
                &MouseMoveEvent {
                    position: point(px(40.0), px(10.0)),
                    ..Default::default()
                },
                cx,
            );
            assert!(!pane.scrollbar_hovered);
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_secs(1));
        cx.run_until_parked();
        pane.read_with(cx, |pane, _| assert!(!pane.scrollbar_visible));
    }

    #[gpui::test]
    fn clamped_scroll_keeps_output_received_before_the_next_frame(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(20, 3, Default::default(), window, cx).unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            let snapshot = {
                let mut terminal = pane.terminal.lock();
                terminal.feed_recording_output(b"old0\r\nold1\r\nold2");
                let previous = terminal.snapshot();
                terminal.snapshot_incremental(&previous)
            };
            pane.snapshot = pane.stamp_snapshot(snapshot);
            pane.snapshot_dirty = false;
            // Output can reach the backend before the pane processes its activity event.
            pane.terminal
                .lock()
                .feed_recording_output(b"\x1b[H\x1b[Jprompt> ");
            pane.handle_scroll(
                &ScrollEvent {
                    delta: ScrollDelta::Lines(point(0.0, -1.0)),
                    ..Default::default()
                },
                cx,
            );
            assert_eq!(pane.snapshot.display_offset, 0);
            assert_eq!(pane.visible_text_snapshot().trim_end(), "prompt>");
            let snapshot = pane.terminal.lock().snapshot_incremental(&pane.snapshot);
            pane.snapshot = pane.stamp_snapshot(snapshot);
            assert_eq!(pane.visible_text_snapshot().trim_end(), "prompt>");
        });
    }

    #[gpui::test]
    fn mcp_reads_leave_scroll_pending_but_bottom_navigation_commits_it(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                // Keep history at capacity so geometry cannot force a full refresh.
                let preferences = TerminalUiPreferences {
                    scrollback_lines: 1,
                    ..Default::default()
                };
                TerminalPane::new_recording_playback(20, 3, preferences, window, cx).unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            let initial = {
                let mut terminal = pane.terminal.lock();
                terminal.feed_recording_output(b"99\r\n100\r\n101\r\n102");
                terminal.snapshot_consuming_damage()
            };
            pane.snapshot = pane.stamp_snapshot(initial);
            pane.terminal.lock().feed_recording_output(b"\r\n103");
            let (observed, _, _) = pane.public_mcp_live_screen();
            assert_eq!(
                TerminalPane::public_mcp_screen_text(&observed),
                "101\n102\n103"
            );
            assert_eq!(pane.visible_text_snapshot(), "100\n101\n102");
            let rendered = pane.terminal.lock().snapshot_incremental(&pane.snapshot);
            pane.snapshot = pane.stamp_snapshot(rendered);
            assert_eq!(pane.visible_text_snapshot(), "101\n102\n103");

            // Already at the bottom: the scroll action itself won't trigger full damage.
            pane.terminal.lock().feed_recording_output(b"\r\n104");
            pane.apply_scroll_action(TerminalScrollAction::Bottom, cx);
            assert_eq!(pane.visible_text_snapshot(), "102\n103\n104");
            let next = pane.terminal.lock().snapshot_incremental(&pane.snapshot);
            assert_eq!(TerminalPane::public_mcp_screen_text(&next), "102\n103\n104");
            assert!(Arc::ptr_eq(
                &next.lines[0].cells,
                &pane.snapshot.lines[0].cells
            ));
        });
    }

    #[gpui::test]
    fn search_initially_selects_match_nearest_viewport(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        for (offset, expected_index, expected_text) in [
            (0, 2, "needle 18"),
            (8, 1, "needle 10"),
            (12, 1, "needle 10"),
            (17, 0, "needle 0"),
        ] {
            let pane = cx.update(|window, cx| {
                cx.new(|cx| {
                    TerminalPane::new_recording_playback(
                        20,
                        3,
                        TerminalUiPreferences::default(),
                        window,
                        cx,
                    )
                    .unwrap()
                })
            });
            pane.update(cx, |pane, cx| {
                let output = (0..20)
                    .map(|row| {
                        if [0, 10, 18].contains(&row) {
                            format!("needle {row}")
                        } else {
                            format!("row {row}")
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\r\n");
                pane.terminal
                    .lock()
                    .feed_recording_output(output.as_bytes());
                pane.terminal.lock().scroll_to_display_offset(offset);
                let snapshot = pane.terminal.lock().snapshot();
                pane.snapshot = pane.stamp_snapshot(snapshot);
                pane.tick(cx);
                pane.set_search_query(Some("needle".into()), None, cx);
            });
            cx.run_until_parked();
            cx.executor().advance_clock(TERMINAL_SEARCH_DEBOUNCE);
            cx.run_until_parked();
            pane.read_with(cx, |pane, _| {
                assert_eq!(
                    pane.search_status().active_match,
                    Some(expected_index),
                    "offset={offset}"
                );
                assert!(
                    pane.visible_text_snapshot().contains(expected_text),
                    "offset={offset}"
                );
            });
            pane.update(cx, |pane, cx| {
                pane.select_next_search_result(true, cx);
                pane.apply_scroll_action(TerminalScrollAction::Top, cx);
                pane.select_next_search_result(true, cx);
                assert_eq!(pane.search_status().active_match, Some(0));
                assert!(pane.visible_text_snapshot().contains("needle 0"));
                pane.select_next_search_result(true, cx);
                assert_eq!(pane.search_status().active_match, Some(1));
                pane.apply_scroll_action(TerminalScrollAction::Bottom, cx);
                pane.select_next_search_result(false, cx);
                assert_eq!(pane.search_status().active_match, Some(2));
                assert!(pane.visible_text_snapshot().contains("needle 18"));
                pane.select_next_search_result(false, cx);
                assert_eq!(pane.search_status().active_match, Some(1));
            });
        }
    }

    #[gpui::test]
    fn search_refresh_preserves_manual_scroll(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        for pending in [false, true] {
            for input in ["wheel", "scrollbar", "keyboard"] {
                let pane = cx.update(|window, cx| {
                    cx.new(|cx| {
                        TerminalPane::new_recording_playback(
                            20,
                            3,
                            TerminalUiPreferences::default(),
                            window,
                            cx,
                        )
                        .unwrap()
                    })
                });
                pane.update(cx, |pane, cx| {
                    let output = (0..20)
                        .map(|row| {
                            if row == 0 || row == 10 {
                                format!("needle {row}")
                            } else {
                                format!("row {row}")
                            }
                        })
                        .collect::<Vec<_>>()
                        .join("\r\n");
                    pane.terminal
                        .lock()
                        .feed_recording_output(output.as_bytes());
                    let snapshot = pane.terminal.lock().snapshot();
                    pane.snapshot = pane.stamp_snapshot(snapshot);
                    pane.apply_scroll_action(TerminalScrollAction::Top, cx);
                    pane.tick(cx);
                    pane.set_search_query(Some("needle".into()), None, cx);
                });
                if !pending {
                    cx.run_until_parked();
                    cx.executor().advance_clock(TERMINAL_SEARCH_DEBOUNCE);
                    cx.run_until_parked();
                    pane.update(cx, |pane, _| {
                        assert_eq!(pane.search_status().match_count, 2);
                        assert_eq!(pane.snapshot.display_offset, 17);
                    });
                }
                let offset = pane.update(cx, |pane, cx| {
                    match input {
                        "wheel" => pane.handle_scroll(
                            &ScrollEvent {
                                delta: ScrollDelta::Lines(point(0.0, -2.0)),
                                ..Default::default()
                            },
                            cx,
                        ),
                        "scrollbar" => {
                            let geometry = pane.scrollbar_geometry().unwrap();
                            pane.set_scrollbar_position(
                                point(geometry.x, geometry.y + geometry.track_height),
                                px(0.0),
                                cx,
                            );
                        }
                        _ => pane.apply_scroll_action(TerminalScrollAction::Bottom, cx),
                    }
                    let offset = pane.snapshot.display_offset;
                    assert!(offset < 17, "{input} must move away from the match");
                    pane.tick(cx);
                    offset
                });
                cx.run_until_parked();
                cx.executor().advance_clock(TERMINAL_SEARCH_DEBOUNCE);
                cx.run_until_parked();
                pane.update(cx, |pane, cx| {
                    assert_eq!(pane.search_status().match_count, 2);
                    assert_eq!(
                        pane.snapshot.display_offset, offset,
                        "{input}, pending={pending}"
                    );
                    let expected = if input == "wheel" { 0 } else { 1 };
                    pane.select_next_search_result(true, cx);
                    assert_eq!(pane.search_status().active_match, Some(expected));
                    assert!(pane.visible_text_snapshot().contains(if expected == 0 {
                        "needle 0"
                    } else {
                        "needle 10"
                    }));
                    pane.select_next_search_result(true, cx);
                    assert_eq!(pane.search_status().active_match, Some(1 - expected));
                });
                let output_offset = pane.update(cx, |pane, cx| {
                    pane.feed_recording_output(b"\r\nneedle 20", cx);
                    pane.tick(cx);
                    pane.snapshot.display_offset
                });
                cx.run_until_parked();
                cx.executor().advance_clock(TERMINAL_SEARCH_DEBOUNCE);
                cx.run_until_parked();
                pane.update(cx, |pane, cx| {
                    assert_eq!(pane.search_status().match_count, 3);
                    assert_eq!(pane.snapshot.display_offset, output_offset);
                    pane.select_next_search_result(false, cx);
                    let expected = if input == "wheel" { 0 } else { 2 };
                    assert_eq!(pane.search_status().active_match, Some(expected));
                    assert!(pane.visible_text_snapshot().contains(if expected == 0 {
                        "needle 0"
                    } else {
                        "needle 20"
                    }));
                    pane.tick(cx);
                    pane.set_search_query(Some("row 5".into()), None, cx);
                });
                cx.run_until_parked();
                cx.executor().advance_clock(TERMINAL_SEARCH_DEBOUNCE);
                cx.run_until_parked();
                pane.update(cx, |pane, _| {
                    assert_eq!(pane.search_status().match_count, 1);
                    assert!(pane.visible_text_snapshot().contains("row 5"));
                });
            }
        }
    }

    #[gpui::test]
    fn selections_keep_their_direction_and_corners_while_output_scrolls(cx: &mut TestAppContext) {
        use TerminalSelectionMode::{Block, Simple};

        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalScrollTestRoot);
        for (mode, anchor, head, shifted_anchor, shifted_head, expected) in [
            (Simple, (0, 0), (0, 4), (-1, 0), (-1, 4), "abcde"),
            (Simple, (1, 3), (0, 1), (0, 3), (-1, 1), "bcde\nfghi"),
            (Block, (1, 3), (0, 1), (0, 3), (-1, 1), "bcd\nghi"),
        ] {
            let pane = cx.update(|window, cx| {
                cx.new(|cx| {
                    TerminalPane::new_recording_playback(
                        20,
                        3,
                        TerminalUiPreferences::default(),
                        window,
                        cx,
                    )
                    .unwrap()
                })
            });
            pane.update(cx, |pane, _cx| {
                pane.terminal
                    .lock()
                    .feed_recording_output(b"abcde\r\nfghij\r\nklmno");
                let snapshot = pane.terminal.lock().snapshot();
                pane.snapshot = pane.stamp_snapshot(snapshot);
                pane.set_selection(Some(TerminalSelection {
                    anchor: TerminalGridPoint {
                        line: anchor.0,
                        col: anchor.1,
                    },
                    head: TerminalGridPoint {
                        line: head.0,
                        col: head.1,
                    },
                    mode,
                }));
                pane.terminal.lock().feed_recording_output(b"\r\npqrst");
                let snapshot = pane.terminal.lock().snapshot();
                pane.snapshot = pane.stamp_snapshot(snapshot);
                assert_eq!(
                    pane.selection.unwrap().anchor,
                    TerminalGridPoint {
                        line: shifted_anchor.0,
                        col: shifted_anchor.1,
                    }
                );
                assert_eq!(
                    pane.selection.unwrap().head,
                    TerminalGridPoint {
                        line: shifted_head.0,
                        col: shifted_head.1,
                    }
                );
                assert_eq!(pane.selected_text_snapshot().as_deref(), Some(expected));
            });
        }
    }

    #[gpui::test]
    fn selection_highlighting_is_opt_in_and_independent_of_search(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    20,
                    3,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            pane.terminal
                .lock()
                .feed_recording_output(b"share share\r\nother text");
            let snapshot = pane.terminal.lock().snapshot();
            pane.snapshot = pane.stamp_snapshot(snapshot);
            pane.set_selection(Some(TerminalSelection {
                anchor: TerminalGridPoint { line: 0, col: 0 },
                head: TerminalGridPoint { line: 0, col: 4 },
                mode: TerminalSelectionMode::Simple,
            }));
            assert!(!pane.selection_highlighting_enabled());
            assert!(pane.selection_highlight_query().is_none());
            pane.set_search_query(Some("other".into()), None, cx);
            pane.set_command_context_highlighting_enabled(false, cx);
            pane.set_selection_highlighting_override(Some(true), cx);
            assert_eq!(
                pane.selection_highlight_query()
                    .as_ref()
                    .map(|query| query.as_str()),
                Some("share")
            );
            assert_eq!(pane.search_status().query.as_deref(), Some("other"));
            assert!(!pane.command_context_highlighting_enabled());
            pane.selecting = true;
            assert!(pane.selection_highlight_query().is_none());
            pane.selecting = false;
            pane.selection.as_mut().unwrap().head = TerminalGridPoint { line: 1, col: 4 };
            assert!(pane.selection_highlight_query().is_none());
            pane.set_selection(None);
            assert!(pane.selection_highlight_query().is_none());
            pane.set_selection(Some(TerminalSelection {
                anchor: TerminalGridPoint { line: 0, col: 5 },
                head: TerminalGridPoint { line: 0, col: 5 },
                mode: TerminalSelectionMode::Semantic,
            }));
            assert!(pane.selection_highlight_query().is_none());
            let snapshot = {
                let mut terminal = pane.terminal.lock();
                terminal.feed_recording_output(b"\x1b[2J\x1b[H");
                terminal.feed_recording_output(&[b'x'; MAX_HIGHLIGHT_PATTERN_LENGTH + 40]);
                terminal.snapshot()
            };
            pane.snapshot = pane.stamp_snapshot(snapshot);
            pane.select_all(cx);
            assert!(pane.selection_highlight_query().is_none());
            pane.set_selection_highlighting_override(Some(false), cx);
            assert!(pane.selection_highlight_query().is_none());
        });
    }

    #[gpui::test]
    fn selection_highlighting_inherits_global_settings_until_overridden(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalScrollTestRoot);
        let mut preferences = TerminalUiPreferences::default();
        preferences.selection_highlighting = true;
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(20, 3, preferences.clone(), window, cx)
                    .unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            assert!(pane.selection_highlighting_enabled());
            assert!(!pane.selection_highlighting_overridden());
            pane.set_selection_highlighting_override(Some(false), cx);
            assert!(!pane.selection_highlighting_enabled());
            assert!(pane.selection_highlighting_overridden());
            // Matching the global value must not silently erase an explicit session choice.
            preferences.selection_highlighting = false;
            pane.set_preferences(preferences.clone(), cx);
            preferences.selection_highlighting = true;
            pane.set_preferences(preferences.clone(), cx);
            assert!(!pane.selection_highlighting_enabled());
            pane.set_selection_highlighting_override(None, cx);
            assert!(pane.selection_highlighting_enabled());
            assert!(!pane.selection_highlighting_overridden());
            preferences.selection_highlighting = false;
            pane.set_preferences(preferences.clone(), cx);
            assert!(!pane.selection_highlighting_enabled());
        });
    }

    #[gpui::test]
    fn selection_highlight_query_survives_scrolling_out_of_view(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    5,
                    2,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        pane.update(cx, |pane, cx| {
            let snapshot = {
                let mut terminal = pane.terminal.lock();
                terminal.feed_recording_output(b"shareshare\r\nother\r\nlast");
                terminal.scroll_to_display_offset(usize::MAX);
                terminal.snapshot()
            };
            pane.snapshot = pane.stamp_snapshot(snapshot);
            let first_line = -(pane.snapshot.display_offset as i32);
            pane.set_selection(Some(TerminalSelection {
                anchor: TerminalGridPoint {
                    line: first_line,
                    col: 0,
                },
                head: TerminalGridPoint {
                    line: first_line + 1,
                    col: 4,
                },
                mode: TerminalSelectionMode::Simple,
            }));
            pane.set_selection_highlighting_override(Some(true), cx);
            assert_eq!(
                pane.selection_highlight_query()
                    .as_ref()
                    .map(|query| query.as_str()),
                Some("shareshare")
            );
            let snapshot = {
                let mut terminal = pane.terminal.lock();
                terminal.scroll_to_display_offset(0);
                terminal.snapshot()
            };
            pane.snapshot = pane.stamp_snapshot(snapshot);
            assert_eq!(
                pane.selection_highlight_query()
                    .as_ref()
                    .map(|query| query.as_str()),
                Some("shareshare")
            );
            pane.set_selection_highlighting_override(Some(false), cx);
            assert!(pane.selection_highlight_query().is_none());
        });
    }

    #[gpui::test]
    fn mouse_priority_and_shift_selection_across_scrollback(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    16,
                    4,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .expect("test terminal pane")
            })
        });
        pane.update(cx, |pane, cx| {
            pane.settings.copy_on_select = false;
            pane.bounds = Some(gpui::Bounds::new(
                point(px(0.0), px(0.0)),
                gpui::size(
                    px(pane.terminal_content_padding_x() + 16.0 * pane.metrics.cell_width_f32()),
                    px(2.0 * TERMINAL_CONTENT_PADDING + 4.0 * pane.metrics.line_height_f32()),
                ),
            ));
            let lines = (0..12).map(|i| format!("line-{i:02}")).collect::<Vec<_>>();
            pane.terminal
                .lock()
                .feed_recording_output(lines.join("\r\n").as_bytes());
            let position = |pane: &TerminalPane, row: usize, col: usize| {
                let origin = pane.content_origin();
                point(
                    origin.x
                        + px(pane.terminal_content_padding_x()
                            + (col as f32 + 0.5) * pane.metrics.cell_width_f32()),
                    origin.y
                        + px(TERMINAL_CONTENT_PADDING
                            + (row as f32 + 0.5) * pane.metrics.line_height_f32()),
                )
            };
            let gesture = |pane: &mut TerminalPane,
                           start: (usize, usize),
                           end: (usize, usize),
                           shift,
                           cx: &mut Context<TerminalPane>| {
                let start_position = position(pane, start.0, start.1);
                let end_position = position(pane, end.0, end.1);
                let modifiers = gpui::Modifiers {
                    shift,
                    ..Default::default()
                };
                pane.handle_mouse_down(
                    &MouseDownEvent {
                        button: MouseButton::Left,
                        position: start_position,
                        modifiers,
                        click_count: 1,
                        first_mouse: false,
                    },
                    cx,
                );
                pane.handle_mouse_up(
                    &MouseUpEvent {
                        button: MouseButton::Left,
                        position: end_position,
                        modifiers,
                        click_count: 1,
                    },
                    cx,
                );
            };
            for require_shift in [false, true] {
                pane.settings.selection_requires_shift = require_shift;
                pane.set_selection(None);
                let snapshot = {
                    let mut terminal = pane.terminal.lock();
                    terminal.scroll_to_display_offset(usize::MAX);
                    terminal.snapshot()
                };
                pane.snapshot = pane.stamp_snapshot(snapshot);
                gesture(pane, (0, 0), (0, 3), true, cx);
                assert_eq!(pane.selected_text_snapshot().as_deref(), Some("line"));
                let snapshot = {
                    let mut terminal = pane.terminal.lock();
                    terminal.scroll_to_display_offset(0);
                    terminal.snapshot()
                };
                pane.snapshot = pane.stamp_snapshot(snapshot);
                gesture(pane, (2, 6), (2, 6), true, cx);
                assert_eq!(pane.selected_text_snapshot(), Some(lines[..11].join("\n")));
                gesture(pane, (1, 6), (1, 6), true, cx);
                assert_eq!(pane.selected_text_snapshot(), Some(lines[..10].join("\n")));
            }
            pane.settings.selection_requires_shift = false;
            gesture(pane, (3, 2), (3, 2), false, cx);
            assert!(pane.selected_text_snapshot().is_none());
            gesture(pane, (2, 6), (1, 0), false, cx);
            assert_eq!(pane.selected_text_snapshot(), Some(lines[9..11].join("\n")));
            gesture(pane, (0, 0), (0, 0), true, cx);
            assert_eq!(pane.selected_text_snapshot(), Some(lines[8..11].join("\n")));

            pane.terminal.lock().feed_recording_output(b"\x1b[?1002h");
            pane.set_selection(None);
            pane.settings.application_mouse_first = false;
            pane.settings.copy_on_select = true;
            gesture(pane, (1, 0), (1, 6), false, cx);
            assert_eq!(pane.selected_text_snapshot().as_deref(), Some("line-09"));
        });
        cx.run_until_parked();
        cx.executor().advance_clock(Duration::from_millis(150));
        cx.run_until_parked();
        pane.update(cx, |_, cx| {
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("line-09")
            );
        });
    }

    #[gpui::test]
    fn touchpad_scroll_start_preserves_fractional_visual_position(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_window, _cx| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    DEFAULT_COLS,
                    DEFAULT_ROWS,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .expect("test terminal pane")
            })
        });

        pane.update(cx, |pane, _cx| {
            let previous_offset = px(pane.metrics.line_height_f32() * 0.25);
            let event_offset = px(pane.metrics.line_height_f32() * 0.125);
            pane.scroll_input_remainder_px = previous_offset;
            pane.smooth_scroll_offset_px = previous_offset;

            let scroll_delta = pane
                .determine_scroll_delta(
                    &ScrollEvent {
                        delta: ScrollDelta::Pixels(point(px(0.0), event_offset)),
                        touch_phase: TouchPhase::Started,
                        ..Default::default()
                    },
                    1.0,
                )
                .expect("touchpad start should consume its first pixel delta");

            assert_eq!(scroll_delta.rows, 0);
            assert_eq!(
                pane.scroll_input_remainder_px,
                previous_offset + event_offset
            );
            assert_eq!(pane.smooth_scroll_offset_px, previous_offset + event_offset);
        });
    }

    fn test_cell(ch: char) -> TerminalCell {
        TerminalCell::new(
            ch,
            TerminalColor::rgb(0xe6, 0xe8, 0xeb),
            TerminalColor::rgb(0x0d, 0x0f, 0x12),
            TerminalAttrs::default(),
            Default::default(),
        )
    }

    #[test]
    fn right_click_paste_is_opt_in_and_preserves_shift_context_menu() {
        use TerminalRightClickAction::*;
        assert!(right_click_paste_requested(
            PasteWithoutMouseTracking,
            TermMode::empty(),
            Modifiers::default(),
        ));
        assert!(!right_click_paste_requested(
            Menu,
            TermMode::empty(),
            Modifiers::default(),
        ));
        assert!(!right_click_paste_requested(
            PasteAlways,
            TermMode::MOUSE_MODE,
            Modifiers {
                shift: true,
                ..Modifiers::default()
            },
        ));
    }

    fn test_row(text: &str, active_input: bool) -> TerminalRow {
        let mut cells = text.chars().map(test_cell).collect::<Vec<_>>();
        if cells.is_empty() {
            cells.push(test_cell(' '));
        }
        let mut row = TerminalRow {
            line_id: 0,
            source_id: 0,
            absolute_line: 0,
            cells: Arc::new(cells),
            wrapped: false,
            active_input,
            signature: 0,
            timestamp_signature: None,
            hints: Default::default(),
        };
        row.refresh_signature();
        row
    }

    fn test_snapshot(lines: Vec<TerminalRow>, cursor_row: usize) -> TerminalSnapshot {
        test_snapshot_with_cursor(lines, cursor_row, 0, 120)
    }

    fn test_snapshot_with_cursor(
        lines: Vec<TerminalRow>,
        cursor_row: usize,
        cursor_col: usize,
        cols: usize,
    ) -> TerminalSnapshot {
        TerminalSnapshot {
            row_reuse: None,
            logical_context: Vec::new(),
            generation: 1,
            cols,
            rows: lines.len(),
            cursor_col,
            cursor_row,
            mouse_cursor: None,
            cursor_shape: TerminalCursorShape::Block,
            display_offset: 0,
            scrollback_lines: 0,
            lines: lines.into(),
            images: Vec::new(),
        }
    }

    #[test]
    fn editor_adapter_gate_requires_alt_screen_fresh_state_and_matching_process() {
        let integration = TerminalEditorIntegrationEvent {
            application: TerminalEditorApplication::Vim,
            mode: TerminalEditorMode::Visual,
            selection: TerminalEditorSelection::Character,
            capabilities: TerminalEditorCapabilities {
                mouse: true,
                clipboard: true,
                edit: true,
            },
            active: true,
        };
        assert!(crate::app::editor_integration_is_usable(
            true,
            TermMode::ALT_SCREEN | TermMode::MOUSE_MODE,
            integration,
            Duration::from_millis(100),
            Some("/usr/bin/vim"),
        ));
        assert!(crate::app::editor_integration_is_usable(
            true,
            TermMode::ALT_SCREEN,
            integration,
            Duration::from_millis(100),
            None,
        ));
        assert!(!crate::app::editor_integration_is_usable(
            true,
            TermMode::NONE,
            integration,
            Duration::from_millis(100),
            Some("vim"),
        ));
        assert!(!crate::app::editor_integration_is_usable(
            true,
            TermMode::ALT_SCREEN,
            integration,
            crate::app::EDITOR_INTEGRATION_HEARTBEAT_TIMEOUT + Duration::from_millis(1),
            Some("vim"),
        ));
        assert!(!crate::app::editor_integration_is_usable(
            true,
            TermMode::ALT_SCREEN,
            integration,
            Duration::from_millis(100),
            Some("tmux"),
        ));
    }

    #[test]
    fn editor_operation_sequences_are_namespaced_per_adapter_family() {
        for application in [
            TerminalEditorApplication::Vim,
            TerminalEditorApplication::Neovim,
        ] {
            assert_eq!(
                editor_operation_bytes(application, TerminalEditorEditOperation::Copy),
                b"\x1b[99;1~"
            );
            assert_eq!(
                editor_operation_bytes(application, TerminalEditorEditOperation::DeleteSelection),
                b"\x1b[99;4~"
            );
        }
        assert_eq!(
            editor_operation_bytes(
                TerminalEditorApplication::Emacs,
                TerminalEditorEditOperation::Copy
            ),
            b"\x1b[99;5~"
        );
        assert_eq!(
            editor_operation_bytes(
                TerminalEditorApplication::Emacs,
                TerminalEditorEditOperation::DeleteSelection
            ),
            b"\x1b[99;8~"
        );
    }

    #[cfg(unix)]
    #[derive(Clone, Copy)]
    struct RealPtyShellModeCase {
        shell_id: &'static str,
        mode_name: &'static str,
        binding_command: &'static str,
    }

    #[cfg(unix)]
    #[test]
    fn free_type_sequences_edit_real_shell_line_modes() {
        let cases = [
            RealPtyShellModeCase {
                shell_id: "bash",
                mode_name: "default",
                binding_command: "",
            },
            RealPtyShellModeCase {
                shell_id: "bash",
                mode_name: "emacs",
                binding_command: "set -o emacs; ",
            },
            RealPtyShellModeCase {
                shell_id: "bash",
                mode_name: "vi",
                binding_command: "set -o vi; ",
            },
            RealPtyShellModeCase {
                shell_id: "zsh",
                mode_name: "default",
                binding_command: "",
            },
            RealPtyShellModeCase {
                shell_id: "zsh",
                mode_name: "emacs",
                binding_command: "bindkey -e; ",
            },
            RealPtyShellModeCase {
                shell_id: "zsh",
                mode_name: "vi",
                binding_command: "bindkey -v; KEYTIMEOUT=1; ",
            },
            RealPtyShellModeCase {
                shell_id: "fish",
                mode_name: "default",
                binding_command: "",
            },
            RealPtyShellModeCase {
                shell_id: "fish",
                mode_name: "emacs",
                binding_command: "fish_default_key_bindings; ",
            },
            RealPtyShellModeCase {
                shell_id: "fish",
                mode_name: "vi",
                binding_command: "fish_vi_key_bindings; ",
            },
        ];
        let mut exercised = Vec::new();

        for case in cases {
            let Some(shell_path) = find_real_pty_shell(case.shell_id) else {
                continue;
            };
            if let Err(error) = validate_free_type_in_real_pty(case, shell_path) {
                panic!(
                    "Free Type PTY validation failed for {} {} mode: {error}",
                    case.shell_id, case.mode_name
                );
            }
            exercised.push(format!("{}:{}", case.shell_id, case.mode_name));
        }

        assert!(
            !exercised.is_empty(),
            "at least one supported interactive shell must be available"
        );
    }

    #[cfg(unix)]
    #[test]
    fn free_type_adapter_edits_real_full_screen_vim_session() {
        let Some(vim_path) = find_real_pty_shell("vim") else {
            return;
        };
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("system clock after Unix epoch")
            .as_nanos();
        let fixture_dir = std::env::temp_dir().join(format!(
            "oxideterm-free-type-vim-{}-{unique}",
            std::process::id()
        ));
        std::fs::create_dir_all(&fixture_dir).expect("create Vim fixture directory");
        let integration_path = fixture_dir.join("oxideterm-free-type.vim");
        let document_path = fixture_dir.join("document.txt");
        std::fs::write(&integration_path, VIM_FREE_TYPE_INTEGRATION_SOURCE)
            .expect("write bundled Vim integration");
        std::fs::write(&document_path, "alpha beta\n").expect("write Vim fixture document");

        let config = LocalPtyConfig {
            shell: Some(ShellInfo::new("vim", "Vim", vim_path).with_args(vec![
                "-Nu".to_string(),
                "NONE".to_string(),
                "-n".to_string(),
                "-i".to_string(),
                "NONE".to_string(),
                "-S".to_string(),
                integration_path.to_string_lossy().into_owned(),
                document_path.to_string_lossy().into_owned(),
            ])),
            load_profile: false,
            ..LocalPtyConfig::default()
        };
        let mut session = TerminalSession::local_with_config_graphics_and_encoding(
            100,
            30,
            config,
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            200,
        )
        .expect("spawn real Vim PTY");

        // The test owns the editor process and fixture directory even when an
        // adapter assertion fails.
        let result = validate_free_type_in_running_vim(&mut session, &document_path);
        session.shutdown();
        let _ = std::fs::remove_dir_all(&fixture_dir);
        if let Err(error) = result {
            panic!("Free Type full-screen Vim validation failed: {error}");
        }
    }

    #[cfg(unix)]
    fn validate_free_type_in_running_vim(
        session: &mut TerminalSession,
        document_path: &std::path::Path,
    ) -> Result<(), String> {
        wait_for_vim_editor_state(
            session,
            TerminalEditorMode::Normal,
            TerminalEditorSelection::None,
        )?;
        let mode = session.mode();
        if !mode.contains(TermMode::ALT_SCREEN) || !mode.intersects(TermMode::MOUSE_MODE) {
            return Err(format!(
                "Vim adapter did not retain alternate-screen mouse ownership: {mode:?}"
            ));
        }

        session
            .write_protocol_bytes(b"vllll")
            .map_err(|error| format!("visual selection failed: {error}"))?;
        wait_for_vim_editor_state(
            session,
            TerminalEditorMode::Visual,
            TerminalEditorSelection::Character,
        )?;

        session
            .write_protocol_bytes(editor_operation_bytes(
                TerminalEditorApplication::Vim,
                TerminalEditorEditOperation::Copy,
            ))
            .map_err(|error| format!("copy operation failed: {error}"))?;
        wait_for_vim_clipboard(session, TerminalEditorClipboardOperation::Copy, "alpha")?;

        session
            .write_protocol_bytes(editor_operation_bytes(
                TerminalEditorApplication::Vim,
                TerminalEditorEditOperation::Cut,
            ))
            .map_err(|error| format!("cut operation failed: {error}"))?;
        wait_for_vim_clipboard(session, TerminalEditorClipboardOperation::Cut, "alpha")?;

        session
            .write_protocol_bytes(editor_operation_bytes(
                TerminalEditorApplication::Vim,
                TerminalEditorEditOperation::PreparePaste,
            ))
            .map_err(|error| format!("paste preparation failed: {error}"))?;
        session
            .write_text("alpha")
            .map_err(|error| format!("paste text failed: {error}"))?;
        session
            .write_protocol_bytes(b"\x1b:wq\r")
            .map_err(|error| format!("Vim save failed: {error}"))?;
        wait_for_real_pty_exit(session)?;

        let document = std::fs::read_to_string(document_path)
            .map_err(|error| format!("read saved Vim document failed: {error}"))?;
        if document != "alpha beta\n" {
            return Err(format!("unexpected saved Vim document: {document:?}"));
        }
        Ok(())
    }

    #[cfg(unix)]
    fn wait_for_vim_editor_state(
        session: &mut TerminalSession,
        expected_mode: TerminalEditorMode,
        expected_selection: TerminalEditorSelection,
    ) -> Result<(), String> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            session.read_pending();
            for event in session.take_events() {
                if let TerminalEvent::EditorIntegration(editor) = event
                    && editor.active
                    && editor.application == TerminalEditorApplication::Vim
                    && editor.mode == expected_mode
                    && editor.selection == expected_selection
                {
                    return Ok(());
                }
            }
            if !session.lifecycle().is_running() {
                return Err("Vim exited before reporting editor state".to_string());
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Err(format!(
            "timed out waiting for Vim {expected_mode:?}/{expected_selection:?}"
        ))
    }

    #[cfg(unix)]
    fn wait_for_vim_clipboard(
        session: &mut TerminalSession,
        expected_operation: TerminalEditorClipboardOperation,
        expected_text: &str,
    ) -> Result<(), String> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            session.read_pending();
            for event in session.take_events() {
                if let TerminalEvent::EditorClipboard(clipboard) = event
                    && clipboard.application == TerminalEditorApplication::Vim
                    && clipboard.operation == expected_operation
                {
                    return (clipboard.text.as_str() == expected_text)
                        .then_some(())
                        .ok_or_else(|| {
                            format!(
                                "unexpected Vim clipboard text length: {}",
                                clipboard.text.len()
                            )
                        });
                }
            }
            if !session.lifecycle().is_running() {
                return Err("Vim exited before reporting clipboard text".to_string());
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Err(format!(
            "timed out waiting for Vim {expected_operation:?} clipboard event; screen={:?}",
            session.buffer_text()
        ))
    }

    #[cfg(unix)]
    fn wait_for_real_pty_exit(session: &mut TerminalSession) -> Result<(), String> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            session.read_pending();
            if !session.lifecycle().is_running() {
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Err("timed out waiting for real PTY process exit".to_string())
    }

    #[cfg(unix)]
    fn validate_free_type_in_real_pty(
        case: RealPtyShellModeCase,
        shell_path: std::path::PathBuf,
    ) -> Result<(), String> {
        let config = LocalPtyConfig {
            shell: Some(ShellInfo::new(case.shell_id, case.shell_id, shell_path)),
            env: std::collections::HashMap::from([
                ("INPUTRC".to_string(), "/dev/null".to_string()),
                ("EDITOR".to_string(), String::new()),
                ("VISUAL".to_string(), String::new()),
            ]),
            load_profile: false,
            ..LocalPtyConfig::default()
        };
        let mut session = TerminalSession::local_with_config_graphics_and_encoding(
            160,
            24,
            config,
            GraphicsOptions::default(),
            TerminalEncoding::Utf8,
            200,
        )
        .map_err(|error| format!("spawn failed: {error}"))?;

        // Every real PTY test owns its shell and always shuts it down before
        // returning, including validation failures.
        let result = validate_free_type_in_running_pty(&mut session, case);
        session.shutdown();
        result
    }

    #[cfg(unix)]
    fn validate_free_type_in_running_pty(
        session: &mut TerminalSession,
        case: RealPtyShellModeCase,
    ) -> Result<(), String> {
        let prompt_setup = match case.shell_id {
            "fish" => "function fish_prompt; printf 'OT> '; end; function fish_right_prompt; end; ",
            "zsh" => "PROMPT='OT> '; RPROMPT=''; ",
            _ => "PS1='OT> '; PS2='OT2> '; ",
        };
        let setup_command = format!(
            "{}{}printf 'OT_SETUP_%s\\n' READY",
            case.binding_command, prompt_setup
        );
        submit_real_pty_command(session, &setup_command, &[])?;
        wait_for_real_pty_text(session, "OT_SETUP_READY")?;

        let insert_command = "printf 'OT_RESULT:%s\\n' abef";
        let insert_target = insert_command
            .rfind("abef")
            .map(|index| index + 2)
            .ok_or_else(|| "insert fixture is missing its argument".to_string())?;
        let insert_snapshot = test_snapshot_with_cursor(
            vec![test_row(insert_command, true)],
            0,
            insert_command.len(),
            160,
        );
        let insert_state = TerminalAutosuggestInputState {
            value: insert_command.to_string(),
            cursor_index: insert_command.len(),
            is_cursor_at_end: true,
        };
        let insert_bytes = free_type_command_edit_bytes(
            &insert_snapshot,
            TerminalPoint {
                row: 0,
                col: insert_target,
            },
            &insert_state,
            "cd",
            false,
            session.mode(),
        )
        .ok_or_else(|| "Free Type insertion bytes were not generated".to_string())?;
        submit_real_pty_command(session, insert_command, &insert_bytes)?;
        wait_for_real_pty_text(session, "OT_RESULT:abcdef")?;

        let move_command = "printf 'OT_MOVE:%s\\n' cdefab";
        let source_start = move_command
            .rfind("cdefab")
            .ok_or_else(|| "move fixture is missing its argument".to_string())?;
        let move_snapshot = test_snapshot_with_cursor(
            vec![test_row(move_command, true)],
            0,
            move_command.len(),
            160,
        );
        let move_selection = TerminalSelection {
            anchor: TerminalGridPoint {
                line: 0,
                col: source_start,
            },
            head: TerminalGridPoint {
                line: 0,
                col: source_start + 1,
            },
            mode: TerminalSelectionMode::Simple,
        };
        let move_state = TerminalAutosuggestInputState {
            value: move_command.to_string(),
            cursor_index: move_command.len(),
            is_cursor_at_end: true,
        };
        let move_bytes = free_type_selection_move_bytes(
            &move_snapshot,
            move_selection,
            TerminalPoint {
                row: 0,
                col: move_command.len(),
            },
            &move_state,
            session.mode(),
        )
        .ok_or_else(|| "Free Type move bytes were not generated".to_string())?;
        submit_real_pty_command(session, move_command, &move_bytes)?;
        wait_for_real_pty_text(session, "OT_MOVE:efabcd")?;
        for (index, query) in ["gts", "设置", "e\u{301}"].into_iter().enumerate() {
            let state = TerminalAutosuggestInputState {
                value: query.into(),
                cursor_index: query.len(),
                is_cursor_at_end: true,
            };
            let command = format!("printf 'OT_FUZZY_%s\\n' {index}");
            let edit = terminal_autosuggest_edit_bytes(&state, &command, false, session.mode())
                .ok_or("suggestion edit bytes were not generated")?;
            submit_real_pty_command(session, query, &edit)?;
            wait_for_real_pty_text(session, &format!("OT_FUZZY_{index}"))?;
        }
        if case.mode_name == "emacs" && matches!(case.shell_id, "bash" | "zsh") {
            validate_history_search_click_in_real_pty(session)?;
        }
        Ok(())
    }

    #[cfg(unix)]
    fn validate_history_search_click_in_real_pty(
        session: &mut TerminalSession,
    ) -> Result<(), String> {
        for cols in [160, 40] {
            session
                .resize_with_cell_size(cols, 24, 0, 0)
                .map_err(|e| e.to_string())?;
            for (argument, query, target_char, result) in [
                ("alpha_bravo_charlie", "bravo", 'c', "alpha_bravo_Xcharlie"),
                ("alpha_你好世界_tail", "tail", '你', "alpha_X你好世界_tail"),
            ] {
                for accept_first in [false, true] {
                    let prefix = format!("OT_S{cols}_{}:", u8::from(accept_first));
                    let command = format!("printf '{prefix}%s\\n' {argument}");
                    submit_real_pty_command(session, &command, &[])?;
                    wait_for_real_pty_text(session, &format!("{prefix}{argument}"))?;
                    session
                        .write_protocol_bytes(b"\x12")
                        .map_err(|e| e.to_string())?;
                    session.write_text(query).map_err(|e| e.to_string())?;
                    let mut snapshot = wait_for_real_pty_search_state(session, true, &command)?;
                    if accept_first {
                        session
                            .write_protocol_bytes(b"\x05")
                            .map_err(|e| e.to_string())?;
                        snapshot = wait_for_real_pty_search_state(session, false, &command)?;
                    }
                    let (start, end) =
                        active_input_block_bounds(&snapshot).ok_or("missing active input")?;
                    let search_range = history_search_command_range(&snapshot);
                    let target = (start..=end)
                        .find_map(|row| {
                            snapshot.lines[row]
                                .cells
                                .iter()
                                .enumerate()
                                .position(|(col, cell)| {
                                    cell.ch == target_char
                                        && search_range.as_ref().is_none_or(|range| {
                                            range.contains(&(row * snapshot.cols + col))
                                        })
                                })
                                .map(|col| TerminalPoint { row, col })
                        })
                        .ok_or("history result target is not visible")?;
                    let bytes = if accept_first {
                        free_type_cursor_move_bytes(
                            active_input_cursor_move(&snapshot, target, None)
                                .ok_or("accepted history result is not editable")?,
                            session.mode(),
                        )
                        .unwrap_or_default()
                    } else {
                        history_search_click_bytes(
                            &snapshot,
                            target,
                            history_search_command_range(&snapshot)
                                .ok_or("missing history search range")?,
                            session.mode(),
                        )
                        .ok_or("search click rejected")?
                    };
                    session
                        .write_protocol_bytes(&bytes)
                        .map_err(|e| e.to_string())?;
                    session
                        .write_protocol_bytes(b"X\r")
                        .map_err(|e| e.to_string())?;
                    wait_for_real_pty_text(session, &format!("{prefix}{result}"))?;
                }
            }
        }
        Ok(())
    }

    #[cfg(unix)]
    fn wait_for_real_pty_search_state(
        session: &mut TerminalSession,
        searching: bool,
        command: &str,
    ) -> Result<TerminalSnapshot, String> {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            session.read_pending();
            let snapshot = session.snapshot();
            // A PTY read can contain only the search prompt, or only the first part of
            // its dismissal. Wait for the recalled command as well as the mode change.
            if history_search_command_range(&snapshot).is_some() == searching
                && let Some((start, end)) = active_input_block_bounds(&snapshot)
            {
                // Wide glyph spacers and Readline's wrap padding are layout, not input.
                // Exact command contents are checked by executing the edited result below.
                let input = snapshot.lines[start..=end]
                    .iter()
                    .map(TerminalRow::text)
                    .collect::<String>();
                let input = input.split_whitespace().collect::<String>();
                let expected = command.split_whitespace().collect::<String>();
                if input.ends_with(&expected) {
                    return Ok(snapshot);
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Err(format!(
            "timed out waiting for history search redraw (searching={searching}, command={command:?}); screen={:?}",
            session.buffer_text()
        ))
    }

    #[cfg(unix)]
    fn submit_real_pty_command(
        session: &mut TerminalSession,
        command: &str,
        edit_bytes: &[u8],
    ) -> Result<(), String> {
        session
            .write_text(command)
            .map_err(|error| format!("command input failed: {error}"))?;
        session
            .write_protocol_bytes(edit_bytes)
            .map_err(|error| format!("Free Type edit input failed: {error}"))?;
        session
            .write_protocol_bytes(b"\r")
            .map_err(|error| format!("command submit failed: {error}"))
    }

    #[cfg(unix)]
    fn wait_for_real_pty_text(session: &mut TerminalSession, expected: &str) -> Result<(), String> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut screen = String::new();
        while std::time::Instant::now() < deadline {
            session.read_pending();
            screen = session.buffer_text();
            if screen.contains(expected) {
                return Ok(());
            }
            if !session.lifecycle().is_running() {
                return Err(format!(
                    "shell exited before producing {expected:?}; screen={screen:?}"
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        Err(format!(
            "timed out waiting for {expected:?}; screen={screen:?}"
        ))
    }

    #[cfg(unix)]
    fn find_real_pty_shell(name: &str) -> Option<std::path::PathBuf> {
        std::env::var_os("PATH")
            .into_iter()
            .flat_map(|path| std::env::split_paths(&path).collect::<Vec<_>>())
            .map(|directory| directory.join(name))
            .find(|candidate| candidate.is_file())
    }

    #[cfg(unix)]
    #[test]
    fn local_zsh_command_copy_follows_independent_pane_preferences() {
        use oxideterm_terminal::TerminalCommandMarkEvent;

        let Some(zsh) = find_real_pty_shell("zsh") else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join(".zshrc"),
            "PROMPT='%F{green}probe>%f '\nbindkey -e\nalias ll='print -r -- listing'\n",
        )
        .unwrap();
        std::fs::write(dir.path().join("probe-file"), "").unwrap();
        let config = LocalPtyConfig {
            shell: Some(ShellInfo::new("zsh", "Zsh", zsh)),
            cwd: Some(dir.path().to_owned()),
            env: [("ZDOTDIR".into(), dir.path().display().to_string())].into(),
            ..Default::default()
        };
        for (marks, folding, hover) in [
            (true, false, true),
            (true, false, false),
            (false, true, false),
            (false, false, true),
            (false, false, false),
        ] {
            let preferences = TerminalUiPreferences {
                command_marks_enabled: marks,
                command_folding_enabled: folding,
                command_marks_show_hover_actions: hover,
                auto_detect_command_boundaries: false,
                current_directory_awareness_enabled: false,
                ..Default::default()
            };
            let launch = TerminalPane::prepare_local_session(&preferences, None);
            let shared = launch(config.clone()).unwrap();
            let mut session = shared.lock();
            wait_for_real_pty_text(&mut session, "probe>").unwrap();
            session.write_text("ll\r").unwrap();
            wait_for_real_pty_text(&mut session, "listing\nprobe>").unwrap();
            // Only Zsh knows the submitted text after history recall and Tab completion.
            session
                .write_text("\x1b[A\rprint -r -- ./probe-\t\r")
                .unwrap();
            wait_for_real_pty_text(&mut session, "\n./probe-file\nprobe>").unwrap();
            session.write_text("print -r -- failed; false\r").unwrap();
            wait_for_real_pty_text(&mut session, "\nfailed\nprobe>").unwrap();
            let mut copied = Vec::new();
            let mut statuses = Vec::new();
            for event in session.take_events() {
                match event {
                    TerminalEvent::CommandMark(TerminalCommandMarkEvent::Closed(mark)) => {
                        statuses.push(mark.exit_code);
                        let command = mark.copyable_command().expect("copyable Zsh command");
                        copied.push(session.try_command_output(&mark, Some(command)).unwrap());
                    }
                    TerminalEvent::CwdChanged { .. } => panic!("directory reporting is off"),
                    _ => {}
                }
            }
            session.shutdown();
            assert_eq!(statuses, [Some(0), Some(0), Some(0), Some(1)]);
            assert_eq!(
                copied,
                [
                    "ll\nlisting",
                    "ll\nlisting",
                    "print -r -- ./probe-file\n./probe-file",
                    "print -r -- failed; false\nfailed"
                ],
                "marks={marks}, folding={folding}, hover={hover}"
            );
        }
    }

    #[test]
    fn smart_copy_yields_ctrl_c_to_tui_modes() {
        assert!(smart_copy_selection_is_owned_by_terminal_ui(
            TermMode::default()
        ));
        assert!(!smart_copy_selection_is_owned_by_terminal_ui(
            TermMode::ALT_SCREEN
        ));
        assert!(!smart_copy_selection_is_owned_by_terminal_ui(
            TermMode::MOUSE_REPORT_CLICK
        ));
    }

    #[gpui::test]
    fn explicit_copy_copies_selection_in_tui_modes_without_sending_ctrl_c(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| TerminalScrollTestRoot);
        let pane = cx.update(|window, cx| {
            cx.set_global(TerminalKeybindings {
                bindings: vec![(
                    gpui::KeyBinding::new("ctrl-insert", gpui::NoAction {}, None),
                    TerminalShortcut::Copy,
                )],
                normalize: |key| Some(key.clone()),
            });
            cx.new(|cx| {
                TerminalPane::new_recording_playback(
                    24,
                    4,
                    TerminalUiPreferences::default(),
                    window,
                    cx,
                )
                .unwrap()
            })
        });
        let delivered = Rc::new(std::cell::RefCell::new(Vec::new()));
        let output = delivered.clone();
        pane.update(cx, |pane, cx| {
            pane.test_accepts_input = true;
            pane.set_input_broadcaster(Some(Rc::new(move |_, bytes, _| {
                output.borrow_mut().push(bytes.to_vec());
            })));
            let select_word = |pane: &mut TerminalPane| {
                let snapshot = pane.terminal.lock().snapshot();
                pane.snapshot = pane.stamp_snapshot(snapshot);
                pane.set_selection(Some(TerminalSelection {
                    anchor: TerminalGridPoint { line: 0, col: 0 },
                    head: TerminalGridPoint { line: 0, col: 4 },
                    mode: TerminalSelectionMode::Simple,
                }));
            };

            // Normal screen, alternate screen, and mouse-tracking TUI modes must all
            // copy via explicit Copy regardless of smart_copy.
            for (sequence, expected, smart_copy) in [
                (b"shell line".as_slice(), "shell", true),
                (b"\x1b[?1049h\x1b[Hnano1 text".as_slice(), "nano1", true),
                (b"\x1b[?1000h\x1b[Hless1 text".as_slice(), "less1", false),
            ] {
                pane.settings.smart_copy = smart_copy;
                pane.terminal.lock().feed_recording_output(sequence);
                select_word(pane);
                cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
                pane.copy_to_clipboard(cx);
                assert_eq!(
                    cx.read_from_clipboard().and_then(|item| item.text()),
                    Some(expected.to_string()),
                    "explicit copy_to_clipboard must copy in smart_copy={smart_copy}"
                );
            }
            assert!(
                delivered.borrow().is_empty(),
                "explicit copy_to_clipboard must never emit 0x03 to PTY"
            );

            // Alternate copy shortcut shares identical explicit-copy semantics in TUI mode.
            select_word(pane);
            cx.write_to_clipboard(ClipboardItem::new_string("sentinel".into()));
            let copy_alternate = KeyDownEvent {
                keystroke: gpui::Keystroke::parse("ctrl-insert").unwrap(),
                is_held: false,
                prefer_character_input: false,
            };
            assert!(pane.handle_key(&copy_alternate, cx));
            assert_eq!(
                cx.read_from_clipboard().and_then(|item| item.text()),
                Some("less1".to_string())
            );
            assert!(delivered.borrow().is_empty());

            // Bare Ctrl+C in alternate screen keeps sending 0x03 to the TUI application.
            pane.settings.smart_copy = true;
            select_word(pane);
            cx.write_to_clipboard(ClipboardItem::new_string("keep".into()));
            let bare_ctrl_c = KeyDownEvent {
                keystroke: gpui::Keystroke::parse("ctrl-c").unwrap(),
                is_held: false,
                prefer_character_input: false,
            };
            assert!(pane.handle_key(&bare_ctrl_c, cx));
            assert_eq!(
                cx.read_from_clipboard().and_then(|item| item.text()),
                Some("keep".to_string())
            );
            assert_eq!(delivered.borrow().as_slice(), &[b"\x03".to_vec()]);
        });
    }

    #[test]
    fn linux_insert_shortcuts_map_to_clipboard_actions() {
        assert!(is_legacy_terminal_copy_shortcut(
            "insert",
            Modifiers {
                control: true,
                ..Modifiers::default()
            }
        ));
        assert!(is_legacy_terminal_paste_shortcut(
            "insert",
            Modifiers {
                shift: true,
                ..Modifiers::default()
            }
        ));
        assert!(!is_legacy_terminal_copy_shortcut(
            "insert",
            Modifiers {
                control: true,
                shift: true,
                ..Modifiers::default()
            }
        ));
    }

    #[test]
    fn free_type_clipboard_shortcuts_follow_platform_edit_modifiers() {
        let paste = FreeTypeClipboardShortcut::Paste;
        assert!(paste.accepts_binding(Some(TerminalShortcut::Paste), true));
        assert!(!paste.accepts_binding(Some(TerminalShortcut::SelectAll), true));
        assert!(!paste.accepts_binding(None, true));
        assert!(paste.accepts_binding(None, false));
        let mac_modifiers = Modifiers {
            platform: true,
            ..Modifiers::default()
        };
        let other_modifiers = Modifiers {
            control: true,
            ..Modifiers::default()
        };

        assert_eq!(
            free_type_clipboard_shortcut("c", mac_modifiers, true),
            Some(FreeTypeClipboardShortcut::Copy)
        );
        assert_eq!(
            free_type_clipboard_shortcut("x", other_modifiers, false),
            Some(FreeTypeClipboardShortcut::Cut)
        );
        assert_eq!(
            free_type_clipboard_shortcut("v", other_modifiers, false),
            Some(FreeTypeClipboardShortcut::Paste)
        );
        assert_eq!(
            free_type_clipboard_shortcut("c", other_modifiers, true),
            None
        );
        assert_eq!(
            free_type_clipboard_shortcut(
                "v",
                Modifiers {
                    control: true,
                    shift: true,
                    ..Modifiers::default()
                },
                false
            ),
            None
        );
    }

    #[test]
    fn terminal_link_activation_follows_modifier_preference() {
        assert!(terminal_link_activation_allowed(
            Modifiers::default(),
            false
        ));
        assert!(!terminal_link_activation_allowed(
            Modifiers::default(),
            true
        ));
        let link_modifier = if cfg!(target_os = "macos") {
            Modifiers {
                platform: true,
                ..Modifiers::default()
            }
        } else {
            Modifiers {
                control: true,
                ..Modifiers::default()
            }
        };
        assert!(terminal_link_activation_allowed(link_modifier, true));
    }

    #[test]
    fn privilege_prompt_enter_submit_rules_preserve_confirmation_boundaries() {
        for (modifiers, has_inline_hint, expected) in [
            (Modifiers::default(), false, false),
            (Modifiers::default(), true, true),
            (
                Modifiers {
                    shift: true,
                    ..Modifiers::default()
                },
                true,
                false,
            ),
        ] {
            assert_eq!(
                privilege_prompt_enter_requests_submit("enter", modifiers, has_inline_hint),
                expected
            );
        }
    }

    #[test]
    fn free_type_mode_respects_command_edit_conflict_guards() {
        assert!(free_type_mode_allows_command_edit(
            true,
            TermMode::default(),
            Modifiers::default()
        ));
        assert!(!free_type_mode_allows_command_edit(
            false,
            TermMode::default(),
            Modifiers::default()
        ));
        assert!(!free_type_mode_allows_command_edit(
            true,
            TermMode::ALT_SCREEN,
            Modifiers::default()
        ));
        assert!(!free_type_mode_allows_command_edit(
            true,
            TermMode::MOUSE_REPORT_CLICK,
            Modifiers::default()
        ));
        assert!(free_type_mode_allows_command_edit(
            true,
            TermMode::BRACKETED_PASTE,
            Modifiers::default()
        ));
        assert!(free_type_mode_allows_command_edit(
            true,
            TermMode::KITTY_KEYBOARD_PROTOCOL,
            Modifiers::default()
        ));
        assert!(!free_type_mode_allows_command_edit(
            true,
            TermMode::default(),
            Modifiers {
                shift: true,
                ..Modifiers::default()
            }
        ));
        assert!(!free_type_mode_allows_command_edit(
            true,
            TermMode::default(),
            Modifiers {
                platform: true,
                ..Modifiers::default()
            }
        ));
    }

    #[test]
    fn free_type_drag_candidate_allows_move_copy_and_replace_but_rejects_conflicts() {
        assert!(free_type_drag_candidate_allowed(
            true,
            TermMode::default(),
            Modifiers::default()
        ));
        assert!(free_type_drag_candidate_allowed(
            true,
            TermMode::default(),
            Modifiers {
                alt: true,
                ..Modifiers::default()
            }
        ));
        assert!(free_type_drag_candidate_allowed(
            true,
            TermMode::default(),
            Modifiers {
                control: true,
                ..Modifiers::default()
            }
        ));
        assert!(!free_type_drag_candidate_allowed(
            false,
            TermMode::default(),
            Modifiers::default()
        ));
        assert!(!free_type_drag_candidate_allowed(
            true,
            TermMode::ALT_SCREEN,
            Modifiers::default()
        ));
        assert!(!free_type_drag_candidate_allowed(
            true,
            TermMode::MOUSE_REPORT_CLICK,
            Modifiers::default()
        ));
        assert!(!free_type_drag_candidate_allowed(
            true,
            TermMode::default(),
            Modifiers {
                shift: true,
                ..Modifiers::default()
            }
        ));
        assert!(!free_type_drag_candidate_allowed(
            true,
            TermMode::default(),
            Modifiers {
                control: true,
                alt: true,
                ..Modifiers::default()
            }
        ));
        assert_eq!(
            free_type_drag_action(Modifiers::default(), true),
            Some(FreeTypeDragAction::MoveSelection)
        );
        assert_eq!(
            free_type_drag_action(
                Modifiers {
                    control: true,
                    ..Modifiers::default()
                },
                true,
            ),
            Some(FreeTypeDragAction::CopySelection)
        );
        assert_eq!(
            free_type_drag_action(
                Modifiers {
                    alt: true,
                    ..Modifiers::default()
                },
                true,
            ),
            Some(FreeTypeDragAction::ReplaceCommand)
        );
        assert_eq!(
            free_type_drag_action(Modifiers::default(), false),
            Some(FreeTypeDragAction::CopySelection)
        );
        assert!(free_type_selected_text_can_be_command_input("plain-text"));
        assert!(!free_type_selected_text_can_be_command_input(""));
        assert!(!free_type_selected_text_can_be_command_input(
            "echo one\necho two"
        ));
        assert!(!free_type_selected_text_can_be_command_input(
            "echo one\recho two"
        ));
    }

    #[test]
    fn free_type_click_after_history_search_uses_the_displayed_command() {
        let mut tracker = super::super::TerminalInputTracker::default();
        tracker.apply_bytes(b"\x12bravo\x05");
        let snapshot = test_snapshot_with_cursor(
            vec![test_row("$ echo alpha bravo charlie", true)],
            0,
            25,
            80,
        );
        assert_eq!(
            active_input_cursor_delta(
                &snapshot,
                TerminalPoint { row: 0, col: 7 },
                tracker.tracked_state().as_ref()
            ),
            Some(-18)
        );
        tracker.apply_bytes(b"\x03");
        assert!(tracker.tracked_state().is_some());
    }

    #[test]
    fn free_type_history_search_click_accepts_without_executing() {
        for (rows, cursor_col, target, expected_steps) in [
            (
                vec![test_row(
                    "(reverse-i-search)`bravo': echo alpha bravo charlie",
                    true,
                )],
                37,
                TerminalPoint { row: 0, col: 44 },
                7,
            ),
            (
                vec![
                    test_row("$ echo alpha bravo charlie", true),
                    test_row("bck-i-search: bravo_", false),
                ],
                12,
                TerminalPoint { row: 0, col: 19 },
                7,
            ),
        ] {
            let snapshot = test_snapshot_with_cursor(rows, 0, cursor_col, 80);
            let range = history_search_command_range(&snapshot).unwrap();
            for mode in [TermMode::default(), TermMode::APP_CURSOR] {
                let bytes =
                    history_search_click_bytes(&snapshot, target, range.clone(), mode).unwrap();
                let mut expected = vec![0x05];
                expected.extend(cursor_motion_bytes(-expected_steps, mode).unwrap());
                assert_eq!(bytes, expected);
            }
            assert!(
                history_search_click_bytes(
                    &snapshot,
                    TerminalPoint { row: 2, col: 0 },
                    range,
                    TermMode::default()
                )
                .is_none()
            );
        }
        let snapshot = test_snapshot_with_cursor(
            vec![test_row("(reverse-i-search)`missing': ", true)],
            0,
            27,
            80,
        );
        assert!(
            history_search_click_bytes(
                &snapshot,
                TerminalPoint { row: 0, col: 30 },
                history_search_command_range(&snapshot).unwrap(),
                TermMode::default()
            )
            .is_none()
        );
    }

    #[test]
    fn free_type_untracked_click_counts_wide_characters_across_wrapped_rows() {
        let mut terminal =
            oxideterm_terminal::TerminalSession::recording_playback(10, 4, Default::default(), 0);
        // Leave the cursor beyond the wrap, not in the emulator's pending-wrap cell.
        terminal.feed_recording_output("$ echo 你好世界 abcd".as_bytes());
        let snapshot = terminal.snapshot();
        assert_eq!(
            active_input_cursor_delta(&snapshot, TerminalPoint { row: 0, col: 7 }, None),
            Some(-9)
        );
        assert_eq!(
            active_input_cursor_delta(&snapshot, TerminalPoint { row: 1, col: 6 }, None),
            Some(-5)
        );
    }

    #[test]
    fn free_type_cursor_delta_stays_inside_active_input_block() {
        let snapshot = test_snapshot_with_cursor(
            vec![
                test_row("output", false),
                test_row("prompt command", true),
                test_row("wrapped continuation", true),
            ],
            1,
            7,
            20,
        );

        assert_eq!(
            active_input_cursor_delta(&snapshot, TerminalPoint { row: 1, col: 12 }, None),
            Some(5)
        );
        assert_eq!(
            active_input_cursor_delta(&snapshot, TerminalPoint { row: 2, col: 2 }, None),
            Some(15)
        );
        assert_eq!(
            active_input_cursor_delta(&snapshot, TerminalPoint { row: 0, col: 2 }, None),
            None
        );
    }

    #[test]
    fn free_type_tracked_cursor_delta_handles_wrapped_and_unmarked_target_rows() {
        let input_state = TerminalAutosuggestInputState {
            value: "abcdef".to_string(),
            cursor_index: 6,
            is_cursor_at_end: true,
        };
        for (rows, cursor_col, width, targets) in [
            (
                vec![test_row("$ abc", false), test_row("def", true)],
                2,
                6,
                vec![(0, 3, -5)],
            ),
            (
                vec![test_row("$ ab", true), test_row("cdef", true)],
                4,
                5,
                vec![(0, 2, -6), (0, 4, -5), (1, 2, -2)],
            ),
        ] {
            let snapshot = test_snapshot_with_cursor(rows, 1, cursor_col, width);
            for (row, col, expected) in targets {
                assert_eq!(
                    active_input_cursor_delta(
                        &snapshot,
                        TerminalPoint { row, col },
                        Some(&input_state)
                    ),
                    Some(expected),
                    "width={width}, target=({row}, {col})"
                );
            }
        }
    }

    #[test]
    fn free_type_cursor_delta_handles_wide_grapheme_and_zero_width_cells() {
        // Wide CJK cells advance by character steps rather than terminal columns.
        let wide_snapshot = test_snapshot_with_cursor(vec![test_row("$ 你a", true)], 0, 5, 20);
        let wide_state = TerminalAutosuggestInputState {
            value: "你a".to_string(),
            cursor_index: "你a".len(),
            is_cursor_at_end: true,
        };
        for (col, expected) in [(4, -1), (3, -1), (2, -2)] {
            assert_eq!(
                active_input_cursor_delta(
                    &wide_snapshot,
                    TerminalPoint { row: 0, col },
                    Some(&wide_state),
                ),
                Some(expected),
                "wide col={col}"
            );
        }

        // Combining marks and ZWJ emoji grapheme clusters stay atomic.
        let combining = "e\u{301}x";
        let combining_snapshot =
            test_snapshot_with_cursor(vec![test_row("$ e\u{301}x", true)], 0, 4, 20);
        let combining_state = TerminalAutosuggestInputState {
            value: combining.to_string(),
            cursor_index: combining.len(),
            is_cursor_at_end: true,
        };
        assert_eq!(
            command_cursor_index_for_cell(combining, 1),
            "e\u{301}".len()
        );
        assert_eq!(
            active_input_cursor_delta(
                &combining_snapshot,
                TerminalPoint { row: 0, col: 3 },
                Some(&combining_state),
            ),
            Some(-1)
        );
        let family = "👨\u{200d}👩\u{200d}👧\u{200d}👦x";
        assert_eq!(
            command_cursor_index_for_cell(family, 1),
            "👨\u{200d}👩\u{200d}👧\u{200d}👦".len()
        );

        // Zero-width characters do not consume extra cells.
        let zwsp = "a\u{200b}b";
        assert_eq!(command_cursor_index_for_cell(zwsp, 1), "a".len());
        assert_eq!(command_cursor_index_for_cell(zwsp, 2), zwsp.len());
        let zwsp_state = TerminalAutosuggestInputState {
            value: zwsp.to_string(),
            cursor_index: zwsp.len(),
            is_cursor_at_end: true,
        };
        assert_eq!(
            command_cursor_delta_between(&zwsp_state, "a".len()),
            Some(-2)
        );
    }

    #[test]
    fn free_type_cursor_move_combines_boundary_keys_with_arrow_fallbacks() {
        let input_state = TerminalAutosuggestInputState {
            value: "abcdef".to_string(),
            cursor_index: 6,
            is_cursor_at_end: true,
        };

        let start_move = command_cursor_move_to_index(&input_state, 0).unwrap();
        assert_eq!(
            free_type_cursor_move_bytes(start_move, TermMode::default()).as_deref(),
            Some(b"\x1b[H\x1b[D\x1b[D\x1b[D\x1b[D\x1b[D\x1b[D".as_slice())
        );
        assert_eq!(
            free_type_cursor_move_bytes(start_move, TermMode::APP_CURSOR).as_deref(),
            Some(b"\x1bOH\x1bOD\x1bOD\x1bOD\x1bOD\x1bOD\x1bOD".as_slice())
        );

        let input_state = TerminalAutosuggestInputState {
            value: "abcdef".to_string(),
            cursor_index: 0,
            is_cursor_at_end: false,
        };
        let end_move = command_cursor_move_to_index(&input_state, input_state.value.len()).unwrap();
        assert_eq!(
            free_type_cursor_move_bytes(end_move, TermMode::default()).as_deref(),
            Some(b"\x1b[F\x1b[C\x1b[C\x1b[C\x1b[C\x1b[C\x1b[C".as_slice())
        );
        assert_eq!(
            free_type_cursor_move_bytes(end_move, TermMode::APP_CURSOR).as_deref(),
            Some(b"\x1bOF\x1bOC\x1bOC\x1bOC\x1bOC\x1bOC\x1bOC".as_slice())
        );
    }

    #[test]
    fn free_type_command_edits_and_selection_deletes_preserve_shell_sequences() {
        let snapshot = test_snapshot_with_cursor(vec![test_row("$ abc", true)], 0, 5, 20);
        let input_state = TerminalAutosuggestInputState {
            value: "abc".to_string(),
            cursor_index: 3,
            is_cursor_at_end: true,
        };

        for (replace, expected) in [
            (false, b"\x1b[D\x1b[DXYZ".as_slice()),
            (true, b"\x08\x08\x08XYZ".as_slice()),
        ] {
            assert_eq!(
                free_type_command_edit_bytes(
                    &snapshot,
                    TerminalPoint { row: 0, col: 3 },
                    &input_state,
                    "XYZ",
                    replace,
                    TermMode::default(),
                )
                .as_deref(),
                Some(expected),
                "replace={replace}"
            );
        }
        for (mode, start, end, expected) in [
            (
                TerminalSelectionMode::Semantic,
                3,
                3,
                b"\x1b[D\x08".as_slice(),
            ),
            (
                TerminalSelectionMode::Lines,
                0,
                5,
                b"\x08\x08\x08".as_slice(),
            ),
        ] {
            let selection = TerminalSelection {
                anchor: TerminalGridPoint {
                    line: 0,
                    col: start,
                },
                head: TerminalGridPoint { line: 0, col: end },
                mode,
            };
            assert_eq!(
                free_type_selection_delete_bytes(
                    &snapshot,
                    selection,
                    &input_state,
                    TermMode::default()
                )
                .as_deref(),
                Some(expected),
                "selection mode={mode:?}"
            );
        }
    }

    #[test]
    fn free_type_cut_payload_copies_only_the_editable_command_slice() {
        let snapshot = test_snapshot_with_cursor(vec![test_row("$ 你好abc", true)], 0, 9, 20);
        let selection = TerminalSelection {
            anchor: TerminalGridPoint { line: 0, col: 2 },
            head: TerminalGridPoint { line: 0, col: 5 },
            mode: TerminalSelectionMode::Simple,
        };
        let input_state = TerminalAutosuggestInputState {
            value: "你好abc".to_string(),
            cursor_index: "你好abc".len(),
            is_cursor_at_end: true,
        };

        let (text, bytes) = free_type_selection_cut_payload(
            &snapshot,
            selection,
            &input_state,
            TermMode::default(),
        )
        .expect("command selection should be cuttable");

        assert_eq!(text, "你好");
        assert_eq!(bytes, b"\x1b[D\x1b[D\x1b[D\x08\x08");
    }

    #[test]
    fn free_type_move_selection_handles_targets_and_emoji_graphemes() {
        let snapshot = test_snapshot_with_cursor(vec![test_row("$ abcdef", true)], 0, 8, 20);
        let selection = TerminalSelection {
            anchor: TerminalGridPoint { line: 0, col: 4 },
            head: TerminalGridPoint { line: 0, col: 5 },
            mode: TerminalSelectionMode::Simple,
        };
        let input_state = TerminalAutosuggestInputState {
            value: "abcdef".to_string(),
            cursor_index: "abcdef".len(),
            is_cursor_at_end: true,
        };
        for (target_col, expected) in [
            (2, b"\x1b[D\x1b[D\x08\x08\x1b[H\x1b[D\x1b[Dcd".as_slice()),
            (8, b"cd\x1b[D\x1b[D\x1b[D\x1b[D\x08\x08".as_slice()),
            (5, b"".as_slice()),
        ] {
            assert_eq!(
                free_type_selection_move_bytes(
                    &snapshot,
                    selection,
                    TerminalPoint {
                        row: 0,
                        col: target_col,
                    },
                    &input_state,
                    TermMode::default(),
                )
                .as_deref(),
                Some(expected),
                "target_col={target_col}"
            );
        }

        let command = "a👩‍💻你b";
        let command_width = terminal_text_display_width(command);
        let emoji_snapshot = test_snapshot_with_cursor(
            vec![test_row(&format!("$ {command}"), true)],
            0,
            command_width + 2,
            20,
        );
        let emoji_selection = TerminalSelection {
            anchor: TerminalGridPoint { line: 0, col: 3 },
            head: TerminalGridPoint { line: 0, col: 4 },
            mode: TerminalSelectionMode::Simple,
        };
        let emoji_state = TerminalAutosuggestInputState {
            value: command.to_string(),
            cursor_index: command.len(),
            is_cursor_at_end: true,
        };
        let bytes = free_type_selection_move_bytes(
            &emoji_snapshot,
            emoji_selection,
            TerminalPoint {
                row: 0,
                col: command_width + 2,
            },
            &emoji_state,
            TermMode::default(),
        )
        .expect("emoji selection should move");
        assert_eq!(
            bytes,
            ["👩‍💻".as_bytes(), b"\x1b[D\x1b[D\x1b[D\x08".as_slice()].concat()
        );
    }

    #[test]
    fn privilege_prompt_snapshot_uses_only_the_current_cursor_input_block() {
        let snapshot = test_snapshot(
            vec![
                test_row("old sudo command", false),
                test_row("[sudo] old 的密码:", false),
                test_row("❯ sudo yazi", false),
                test_row("[sudo] lipsc 的密码:", true),
                test_row("status text after cursor", false),
            ],
            3,
        );

        assert_eq!(
            privilege_prompt_text_from_snapshot(&snapshot),
            "[sudo] lipsc 的密码:"
        );
        let snapshot = test_snapshot(
            vec![
                test_row("❯ sudo yazi", false),
                test_row("[sudo] lipsc 的密码:", false),
                test_row("", true),
            ],
            2,
        );

        assert_eq!(privilege_prompt_text_from_snapshot(&snapshot), "");
    }

    #[gpui::test]
    fn command_toolbar_dismisses_on_outside_click_without_consuming_it(cx: &mut TestAppContext) {
        use gpui::prelude::*;
        struct Host(gpui::Entity<TerminalPane>, usize);
        impl Render for Host {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .flex()
                    .child(div().flex_1().h_full().child(self.0.clone()))
                    .child(
                        div().w(px(80.)).h_full().on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|host, _, _, _| host.1 += 1),
                        ),
                    )
            }
        }
        let (host, cx) = cx.add_window_view(|window, cx| {
            Host(
                cx.new(|cx| {
                    ssh_history_pane(
                        TerminalUiPreferences {
                            free_type_mode: true,
                            ..Default::default()
                        },
                        window,
                        cx,
                    )
                }),
                0,
            )
        });
        cx.simulate_resize(gpui::size(px(640.), px(240.)));
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            window.simulate_next_frame(cx);
        });
        cx.run_until_parked();
        let pane = host.read_with(cx, |host, _| host.0.clone());
        pane.update(cx, |pane, cx| {
            pane.toggle_terminal_line_numbers(cx);
            command_frame(
                pane,
                b"\x1b]133;A\x07$ \x1b]133;B\x07first\r\n\x1b]133;C\x07one\r\n\x1b]133;D;0\x07\
                \x1b]133;A\x07$ \x1b]133;B\x07second\r\n\x1b]133;C\x07two\r\n\x1b]133;D;0\x07\
                \x1b]133;A\x07$ \x1b]133;B\x07draft",
                cx,
            );
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let (row, line_number) = pane.read_with(cx, |pane, _| {
            let origin = pane.content_origin();
            let x =
                origin.x + px(pane.terminal_content_padding_x()) + pane.metrics.cell_width * 3.5;
            let y = origin.y + px(TERMINAL_CONTENT_PADDING);
            let height = pane.metrics.line_height;
            let row = move |line: f32| point(x, y + height * (line + 0.5));
            (
                row,
                point(origin.x + px(pane.timestamp_gutter_width() / 2.), row(3.).y),
            )
        });
        let mut click = |position, expected: Option<usize>| {
            cx.simulate_click(position, Default::default());
            cx.update(|window, cx| window.draw(cx).clear(cx));
            pane.read_with(cx, |pane, _| {
                assert_eq!(
                    pane.selected_command_mark_id.as_ref(),
                    expected.map(|index| &pane.command_marks[index].command_id),
                    "click at {position:?}"
                );
            });
            assert_eq!(
                cx.debug_bounds("command-next").is_some(),
                expected.is_some()
            );
        };
        click(row(1.), Some(0));
        click(row(3.), Some(1));
        click(row(3.), None);
        click(row(1.), Some(0));
        click(line_number, None);
        click(row(1.), Some(0));
        click(row(4.), None);
        click(row(1.), Some(0));
        click(row(6.), None);
        click(row(1.), Some(0));
        click(point(px(600.), px(30.)), None);
        click(row(1.), Some(0));
        assert_eq!(host.read_with(cx, |host, _| host.1), 1);

        // Without a toolbar or a local selection gesture, mouse-up cannot dismiss the mark.
        pane.update(cx, |pane, cx| {
            pane.settings.command_marks_show_hover_actions = false;
            pane.settings.selection_requires_shift = true;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_click(row(6.), Default::default());
        pane.read_with(cx, |pane, _| {
            assert_eq!(pane.selected_command_mark_id, None)
        });
        pane.update(cx, |pane, _| {
            let mut text = row(1.);
            text.x = pane.content_origin().x + px(pane.terminal_content_padding_x() + 1.);
            assert_eq!(
                pane.command_at_position(text),
                Some(pane.command_marks[0].command_id.as_str())
            );
        });
    }

    #[gpui::test]
    fn command_toolbar_navigates_from_the_selected_block_and_stops_at_both_ends(
        cx: &mut TestAppContext,
    ) {
        let (pane, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_recording_playback(32, 10, Default::default(), window, cx).unwrap()
        });
        cx.simulate_resize(gpui::size(px(260.0), px(200.0)));
        cx.run_until_parked();
        let ids = pane.update(cx, |pane, cx| {
            // The middle block has a position but no trusted command text or end.
            let stream = format!(
                "\x1b]133;A\x07$ \x1b]133;B\x07first\r\n\x1b]133;C\x07{}\x1b]133;D;0\x07\
                 \x1b]133;A\x07$ middle\r\n\x1b]133;C\x07running\r\n\
                 \x1b]133;A\x07$ \x1b]133;B\x07last\r\n\x1b]133;C\x07done\r\n\x1b]133;D;0\x07",
                "output\r\n".repeat(30)
            );
            command_frame(pane, stream.as_bytes(), cx);
            let ids = pane
                .command_marks
                .iter()
                .map(|m| m.command_id.clone())
                .collect::<Vec<_>>();
            pane.select_command_mark_by_id(Some(ids[2].clone()), cx);
            ids
        });
        for (button, expected) in [
            ("command-next", 2),
            ("command-previous", 1),
            ("command-previous", 0),
            ("command-previous", 0),
            ("command-next", 1),
            ("command-next", 2),
        ] {
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let bounds = cx.debug_bounds(button).expect("visible navigation button");
            assert!(
                bounds.left() >= px(0.) && bounds.right() <= px(260.),
                "{button} outside the pane: {bounds:?}"
            );
            cx.simulate_click(bounds.center(), Default::default());
            pane.read_with(cx, |pane, _| {
                assert_eq!(pane.selected_command_mark_id.as_ref(), Some(&ids[expected]));
                let top = pane.snapshot.scrollback_lines - pane.snapshot.display_offset;
                assert!(
                    (top..top + pane.snapshot.rows)
                        .contains(&pane.command_marks[expected].command_line)
                );
            });
        }
    }

    #[gpui::test]
    fn context_menu_previous_command_targets_owning_command_from_output_and_earlier_from_header(
        cx: &mut gpui::TestAppContext,
    ) {
        use oxideterm_terminal::{
            TerminalCommandMark, TerminalCommandMarkClosedBy, TerminalCommandMarkConfidence,
            TerminalCommandMarkDetectionSource, TerminalCommandPosition,
        };

        let (pane, cx) = cx.add_window_view(|window, cx| {
            TerminalPane::new_recording_playback(80, 12, Default::default(), window, cx).unwrap()
        });
        cx.simulate_resize(gpui::size(px(800.0), px(400.0)));
        cx.run_until_parked();

        // Emit enough lines to create scrollback spanning two commands.
        let mut payload = String::new();
        for i in 0..=45 {
            payload.push_str(&format!("line-{i}\r\n"));
        }
        pane.update(cx, |pane, cx| {
            pane.feed_recording_output(payload.as_bytes(), cx);
            let bounds = gpui::Bounds::new(
                gpui::point(px(0.0), px(0.0)),
                gpui::size(px(800.0), px(400.0)),
            );
            pane.bounds = Some(bounds);
            pane.last_pty_resize = Some((80, 12, 800, 400));
            pane.command_marks = vec![
                TerminalCommandMark {
                    command_id: "cmd-1".to_string(),
                    command: Some("for ((i=1;i<=20;i++)); do echo $i; done".into()),
                    grid: None,
                    start_line: 0,
                    command_line: 0,
                    command_line_clipped: false,
                    output_start: Some(TerminalCommandPosition { line: 1, column: 0 }),
                    output_end: Some(TerminalCommandPosition {
                        line: 20,
                        column: 0,
                    }),
                    end_line: Some(20),
                    is_closed: true,
                    closed_by: Some(TerminalCommandMarkClosedBy::ShellIntegration),
                    exit_code: Some(0),
                    duration_ms: Some(10),
                    detection_source: TerminalCommandMarkDetectionSource::ShellIntegration,
                    submitted_by: None,
                    confidence: TerminalCommandMarkConfidence::High,
                    output_confidence: TerminalCommandMarkConfidence::High,
                    stale: false,
                    started_at: 1,
                    finished_at: Some(11),
                },
                TerminalCommandMark {
                    command_id: "cmd-2".to_string(),
                    command: Some("ls -la".into()),
                    grid: None,
                    start_line: 21,
                    command_line: 22,
                    command_line_clipped: false,
                    output_start: Some(TerminalCommandPosition {
                        line: 23,
                        column: 0,
                    }),
                    output_end: Some(TerminalCommandPosition {
                        line: 44,
                        column: 0,
                    }),
                    end_line: Some(44),
                    is_closed: true,
                    closed_by: Some(TerminalCommandMarkClosedBy::ShellIntegration),
                    exit_code: Some(0),
                    duration_ms: Some(5),
                    detection_source: TerminalCommandMarkDetectionSource::ShellIntegration,
                    submitted_by: None,
                    confidence: TerminalCommandMarkConfidence::High,
                    output_confidence: TerminalCommandMarkConfidence::High,
                    stale: false,
                    started_at: 12,
                    finished_at: Some(17),
                },
            ];
            pane.command_marks_render_cache_dirty = true;
            cx.notify();
        });

        let open_menu_at_absolute_line =
            |pane: &mut TerminalPane, absolute_line: usize, cx: &mut Context<TerminalPane>| {
                let viewport_start = pane
                    .snapshot
                    .scrollback_lines
                    .saturating_sub(pane.snapshot.display_offset);
                let row = absolute_line
                    .checked_sub(viewport_start)
                    .expect("target absolute line must be visible in viewport");
                let y = pane.bounds.unwrap().origin.y
                    + px((row as f32 + 0.5) * pane.metrics.line_height_f32());
                pane.open_terminal_context_menu(
                    &gpui::MouseDownEvent {
                        position: gpui::point(px(40.0), y),
                        button: gpui::MouseButton::Right,
                        ..Default::default()
                    },
                    cx,
                );
                pane.context_menu.clone().expect("context menu opened")
            };

        pane.update(cx, |pane, cx| {
            // 1. Right-clicking in cmd-2's output targets cmd-2 itself (not skipping to cmd-1).
            let menu = open_menu_at_absolute_line(pane, 40, cx);
            assert!(menu.has_previous_command);
            assert!(!menu.has_next_command);
            pane.jump_to_command_mark_from_context_menu(
                menu.reference_line,
                crate::app::TerminalCommandNavigationDirection::Previous,
                cx,
            );
            assert_eq!(pane.selected_command_mark_id.as_deref(), Some("cmd-2"));

            // 2. Right-clicking on cmd-2's multi-line prompt/input header jumps to cmd-1.
            for header_line in [21usize, 22usize] {
                let menu = open_menu_at_absolute_line(pane, header_line, cx);
                assert!(menu.has_previous_command);
                assert!(!menu.has_next_command);
                pane.jump_to_command_mark_from_context_menu(
                    menu.reference_line,
                    crate::app::TerminalCommandNavigationDirection::Previous,
                    cx,
                );
                assert_eq!(pane.selected_command_mark_id.as_deref(), Some("cmd-1"));
                // Scroll back to cmd-2 header for the second iteration.
                pane.jump_to_command_mark_from_context_menu(
                    0,
                    crate::app::TerminalCommandNavigationDirection::Next,
                    cx,
                );
            }

            // 3. Right-clicking in the very first command's output (line 10) still enables
            //    Previous command and jumps back to cmd-1's input line.
            pane.selected_command_mark_id = None;
            {
                let mut terminal = pane.terminal.lock();
                let target_offset = pane.snapshot.scrollback_lines.saturating_sub(5);
                terminal.scroll_to_display_offset(target_offset);
                let snap = terminal.snapshot();
                drop(terminal);
                pane.snapshot = pane.stamp_snapshot(snap);
            }
            let menu = open_menu_at_absolute_line(pane, 10, cx);
            assert!(menu.has_previous_command);
            assert!(menu.has_next_command);
            pane.jump_to_command_mark_from_context_menu(
                menu.reference_line,
                crate::app::TerminalCommandNavigationDirection::Previous,
                cx,
            );
            assert_eq!(pane.selected_command_mark_id.as_deref(), Some("cmd-1"));

            // 4. Right-clicking on cmd-1's input line itself disables Previous and keeps Next.
            let menu = open_menu_at_absolute_line(pane, 0, cx);
            assert!(!menu.has_previous_command);
            assert!(menu.has_next_command);

            // 5. Output whose input line was evicted from scrollback does not pretend to jump.
            pane.command_marks[0].command_line_clipped = true;
            let menu = open_menu_at_absolute_line(pane, 5, cx);
            assert!(!menu.has_previous_command);
            assert!(menu.has_next_command);
        });
    }
}
