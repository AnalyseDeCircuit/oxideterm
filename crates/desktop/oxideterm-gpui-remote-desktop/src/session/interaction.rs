// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;

pub fn remote_desktop_keyboard_capture(
    root: gpui::Stateful<gpui::Div>,
    session: Entity<RemoteDesktopSessionEntity>,
    overrides: serde_json::Map<String, serde_json::Value>,
    matcher: DesktopShortcutMatcher,
) -> gpui::Stateful<gpui::Div> {
    let key_down_session = session.clone();
    let key_up_session = session.clone();
    let key_down_overrides = overrides.clone();
    // Bind the native window directly to its mounted session, independently of the main tab.
    root.capture_key_down(move |event, window, cx| {
        key_down_session.update(cx, |session, cx| {
            session.forward_key_down(event, &key_down_overrides, matcher, cx);
        });
        window.prevent_default();
        cx.stop_propagation();
    })
    .on_key_up(move |event, _window, cx| {
        key_up_session.update(cx, |session, _cx| {
            session.forward_key_up(event, &overrides, matcher);
        });
        cx.stop_propagation();
    })
    .on_modifiers_changed(move |event, _window, cx| {
        session.update(cx, |session, _cx| {
            session.sync_modifiers(event.modifiers);
            session.sync_lock_keys(event.capslock);
        });
        cx.stop_propagation();
    })
}

impl RemoteDesktopSessionEntity {
    pub fn effective_modifier_preset(&self) -> RemoteDesktopModifierPreset {
        resolve_modifier_preset(
            self.session_modifier_preset_override,
            self.profile.session_options.keyboard.modifier_preset,
            self.keyboard_settings.modifier_preset,
        )
    }

    pub fn set_keyboard_settings(
        &mut self,
        settings: RemoteDesktopKeyboardSettings,
        cx: &mut Context<Self>,
    ) {
        let next = resolve_modifier_preset(
            self.session_modifier_preset_override,
            self.profile.session_options.keyboard.modifier_preset,
            settings.modifier_preset,
        );
        if next != self.effective_modifier_preset() {
            self.sync_modifiers(gpui::Modifiers::default());
        }
        self.keyboard_settings = settings;
        cx.notify();
    }

    pub fn set_session_modifier_preset(
        &mut self,
        preset: Option<RemoteDesktopModifierPreset>,
        cx: &mut Context<Self>,
    ) {
        let next = resolve_modifier_preset(
            preset,
            self.profile.session_options.keyboard.modifier_preset,
            self.keyboard_settings.modifier_preset,
        );
        if next != self.effective_modifier_preset() {
            self.sync_modifiers(gpui::Modifiers::default());
        }
        self.session_modifier_preset_override = preset;
        cx.notify();
    }

    pub fn toggle_session_mapping_rule(&mut self, rule_id: &str, cx: &mut Context<Self>) {
        if !self.session_disabled_mapping_ids.remove(rule_id) {
            self.session_disabled_mapping_ids.insert(rule_id.to_owned());
        }
        cx.notify();
    }

    pub fn is_mapping_rule_active(&self, rule: &RemoteDesktopKeyMappingRule) -> bool {
        rule.enabled && !self.session_disabled_mapping_ids.contains(&rule.id)
    }

    pub fn forward_key_down(
        &mut self,
        event: &KeyDownEvent,
        overrides: &serde_json::Map<String, serde_json::Value>,
        matcher: DesktopShortcutMatcher,
        cx: &mut Context<Self>,
    ) {
        if self.keys_menu.open {
            if event.keystroke.key == "escape" {
                self.close_keys_menu(cx);
                self.keys_menu_escape_held = true;
            }
            return;
        }
        // Dismissal owns the repeats and key-up even after the menu disappears.
        if self.keys_menu_escape_held && event.keystroke.key == "escape" {
            if event.is_held {
                return;
            }
            self.keys_menu_escape_held = false;
        }
        self.interrupt_gesture();
        if self.pointer_is_captured() && event.keystroke.key == "escape" {
            // The grab locks the local pointer, so Escape is reserved to release it.
            if self.release_pointer() {
                cx.notify();
            }
            return;
        }
        if desktop_shortcut_matches(&event.keystroke, "remoteDesktop.paste", overrides, matcher) {
            self.release_shortcut_modifiers();
            self.paste_from_system_clipboard(cx);
        } else if desktop_shortcut_matches(
            &event.keystroke,
            "remoteDesktop.copy",
            overrides,
            matcher,
        ) {
            self.release_shortcut_modifiers();
            self.send_control_shortcut("c");
        } else if !self.consume_mapped_key(event) {
            self.handle_key(&event.keystroke, RemoteDesktopKeyState::Pressed);
            self.sync_lock_key_press(&event.keystroke);
        }
    }

    fn consume_mapped_key(&mut self, event: &KeyDownEvent) -> bool {
        let key = &event.keystroke.key;
        if event.is_held
            && !self.suppressed_mapped_keys.is_empty()
            && self
                .suppressed_mapped_keys
                .contains(&RemoteDesktopLocalShortcut::normalize_key(key))
        {
            return true;
        }
        let modifiers = event.keystroke.modifiers;
        let Some(rule) = find_matching_key_mapping(
            &self.keyboard_settings.custom_mappings,
            &self.session_disabled_mapping_ids,
            key,
            modifiers.control,
            modifiers.alt,
            modifiers.shift,
            modifiers.platform,
        ) else {
            return false;
        };
        if !event.is_held {
            // Rejected chords own their key-up too: the host never received a raw press.
            self.suppressed_mapped_keys
                .insert(RemoteDesktopLocalShortcut::normalize_key(key));
            let codes = rule.remote_codes.clone();
            let codes: Vec<_> = codes.iter().map(String::as_str).collect();
            self.send_key_chord(&codes);
        }
        true
    }

    pub fn forward_key_up(
        &mut self,
        event: &KeyUpEvent,
        overrides: &serde_json::Map<String, serde_json::Value>,
        matcher: DesktopShortcutMatcher,
    ) {
        if event.keystroke.key == "escape" && std::mem::take(&mut self.keys_menu_escape_held) {
            return;
        }
        if !self.suppressed_mapped_keys.is_empty()
            && self
                .suppressed_mapped_keys
                .remove(&RemoteDesktopLocalShortcut::normalize_key(
                    &event.keystroke.key,
                ))
        {
            return;
        }
        if self.keys_menu.open {
            return;
        }
        self.interrupt_gesture();
        if !desktop_shortcut_matches(&event.keystroke, "remoteDesktop.paste", overrides, matcher)
            && !desktop_shortcut_matches(&event.keystroke, "remoteDesktop.copy", overrides, matcher)
        {
            self.handle_key(&event.keystroke, RemoteDesktopKeyState::Released);
        }
    }

    pub(super) fn send_request(&mut self, request: RemoteDesktopHelperRequest) {
        self.try_send_request(request);
    }

    pub(super) fn try_send_request(&mut self, request: RemoteDesktopHelperRequest) -> bool {
        if matches!(request, RemoteDesktopHelperRequest::Resize { .. })
            && !self.provider.capabilities.resize
        {
            return false;
        }
        if let RemoteDesktopHelperRequest::Resize { size, .. } = &request {
            self.pending_viewport_resize = None;
            self.state.mark_resize_requested(*size);
        }
        self.last_absolute_move = None;
        let clipboard = match &request {
            RemoteDesktopHelperRequest::ClipboardText { text } => {
                Some(("local_to_remote text", Some(text.len() as u64)))
            }
            RemoteDesktopHelperRequest::PasteText { text } => Some((
                "local_to_remote text",
                Some(text.expose_secret().len() as u64),
            )),
            RemoteDesktopHelperRequest::ClipboardData { data } => {
                Some(("local_to_remote image", Some(data.bytes.len() as u64)))
            }
            _ => None,
        };
        let file_transfer = match &request {
            RemoteDesktopHelperRequest::ClipboardFiles { transfer_id, paths }
            | RemoteDesktopHelperRequest::VncUploadLocalFiles {
                transfer_id,
                local_paths: paths,
                ..
            }
            | RemoteDesktopHelperRequest::SpiceUploadLocalFiles {
                transfer_id,
                local_paths: paths,
            } => Some((
                transfer_id.clone(),
                format!("local_to_remote files={}", paths.len()),
            )),
            RemoteDesktopHelperRequest::VncDownloadRemoteFiles {
                transfer_id,
                remote_paths,
                ..
            } => Some((
                transfer_id.clone(),
                format!("remote_to_local files={}", remote_paths.len()),
            )),
            _ => None,
        };
        let cancelling_transfer = matches!(
            &request,
            RemoteDesktopHelperRequest::CancelVncFileTransfer { .. }
                | RemoteDesktopHelperRequest::SpiceCancelFileTransfer { .. }
        );
        let sent = if let Some(worker) = self.worker.as_ref() {
            worker.send(request)
        } else {
            if matches!(request, RemoteDesktopHelperRequest::Close) {
                self.state
                    .apply_event(RemoteDesktopHelperEvent::Disconnected { reason: None });
            }
            false
        };
        if cancelling_transfer {
            self.observe_desktop(
                oxideterm_audit::AuditCategory::File,
                "desktop_file_transfer",
                "cancel requested",
                if sent {
                    oxideterm_audit::AuditOutcome::CancelRequested
                } else {
                    oxideterm_audit::AuditOutcome::Failed
                },
                None,
            );
        }
        if let Some((detail, bytes)) = clipboard {
            self.observe_desktop(
                oxideterm_audit::AuditCategory::File,
                "desktop_clipboard_transfer",
                detail,
                if sent {
                    oxideterm_audit::AuditOutcome::Sent
                } else {
                    oxideterm_audit::AuditOutcome::Failed
                },
                bytes,
            );
        }
        if let Some((transfer_id, detail)) = file_transfer {
            if let Some(context) = self.audit_context.as_ref() {
                let audit = context.for_request().operation(
                    oxideterm_audit::AuditCategory::File,
                    "desktop_file_transfer",
                    Some(&detail),
                );
                if sent {
                    self.file_audits.insert(transfer_id, audit);
                } else {
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Failed,
                        oxideterm_audit::AuditEvidence::Dispatch,
                        None,
                        None,
                    );
                }
            }
        }
        sent
    }

    fn map_pointer_position(
        &mut self,
        position: Point<Pixels>,
    ) -> Option<RemoteDesktopMappedPoint> {
        self.interrupt_gesture();
        let point = self.geometry.map_window_point(position)?;
        // Servers do not always echo pointer moves. Keep the custom cursor
        // responsive without waiting for a round trip.
        self.state.apply_event(RemoteDesktopHelperEvent::Cursor {
            x: point.x,
            y: point.y,
            width: 0,
            height: 0,
        });
        Some(point)
    }

    pub(super) fn handle_mouse_move(
        &mut self,
        position: Point<Pixels>,
        relative_delta: Option<Point<Pixels>>,
    ) -> bool {
        if self.state.pointer_mode() == RemoteDesktopPointerMode::Relative {
            if !self.pointer_is_captured() {
                if !self.state.local_cursor {
                    // A relative server keeps owning the position; an uncaptured
                    // pointer must not send motion or the remote cursor drifts.
                    return false;
                }
                let previous = self.local_pointer_position.replace(position);
                let Some(previous) = previous else {
                    return false;
                };
                let window_delta = position - previous;
                if window_delta.x == Pixels::ZERO && window_delta.y == Pixels::ZERO {
                    return false;
                }
                let Some((dx, dy)) = self.geometry.map_window_delta(window_delta) else {
                    return false;
                };
                let (dx, dy) = self.clamp_relative_delta(dx, dy);
                if dx == 0.0 && dy == 0.0 {
                    return false;
                }
                self.send_request(RemoteDesktopHelperRequest::RelativeMouseMove { dx, dy });
                self.echo_relative_cursor(dx, dy);
                return true;
            }
            let Some(delta) = relative_delta else {
                return false;
            };
            let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
            if dx == 0.0 && dy == 0.0 {
                return false;
            }
            let (dx, dy) = self.clamp_relative_delta(dx, dy);
            if dx == 0.0 && dy == 0.0 {
                self.echo_relative_cursor(delta.x.into(), delta.y.into());
                return false;
            }
            self.send_request(RemoteDesktopHelperRequest::RelativeMouseMove { dx, dy });
            self.echo_relative_cursor(dx, dy);
            return true;
        }
        let Some(point) = self.map_pointer_position(position) else {
            return false;
        };
        if self.last_absolute_move == Some(point) {
            return false;
        }
        if self.try_send_request(RemoteDesktopHelperRequest::MouseMove {
            x: point.x,
            y: point.y,
        }) {
            self.last_absolute_move = Some(point);
        }
        true
    }

    fn clamp_relative_delta(&self, dx: f32, dy: f32) -> (f32, f32) {
        let (Some((x, y)), Some(size)) = (
            self.relative_cursor_estimate,
            self.state
                .frame_size()
                .or_else(|| self.geometry.viewport_size()),
        ) else {
            return (dx, dy);
        };
        let max_x = size.width.saturating_sub(1) as f32;
        let max_y = size.height.saturating_sub(1) as f32;
        (dx.clamp(-x, max_x - x), dy.clamp(-y, max_y - y))
    }

    fn echo_relative_cursor(&mut self, dx: f32, dy: f32) {
        let cursor = self.state.cursor();
        let (base_x, base_y) = self
            .relative_cursor_estimate
            .unwrap_or((cursor.x as f32, cursor.y as f32));
        let bounds = self
            .state
            .frame_size()
            .or_else(|| self.geometry.viewport_size());
        let (next_x, next_y) = match bounds {
            Some(size) => {
                let max_x = size.width.saturating_sub(1) as f32;
                let max_y = size.height.saturating_sub(1) as f32;
                (
                    (base_x + dx).clamp(0.0, max_x),
                    (base_y + dy).clamp(0.0, max_y),
                )
            }
            None => ((base_x + dx).max(0.0), (base_y + dy).max(0.0)),
        };
        self.relative_cursor_estimate = Some((next_x, next_y));
        self.state.apply_event(RemoteDesktopHelperEvent::Cursor {
            x: next_x.round() as u32,
            y: next_y.round() as u32,
            width: 0,
            height: 0,
        });
    }

    pub(super) fn pointer_is_captured(&self) -> bool {
        self.pointer_capture.is_some()
    }

    /// Captures the local pointer for a relative-pointer server. The guard owns
    /// the platform grab and is dropped by [`Self::release_pointer`].
    pub(super) fn capture_pointer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.pointer_capture.is_some() {
            return true;
        }
        if self.state.pointer_mode() != RemoteDesktopPointerMode::Relative {
            return false;
        }
        if self.state.local_cursor {
            // The local pointer stays visible and drives the server via position deltas.
            return false;
        }
        let Ok(capture) = window.capture_relative_mouse() else {
            return false;
        };
        self.pointer_capture = Some(capture);
        self.state.set_pointer_captured(true);
        let cursor = self.state.cursor();
        self.relative_cursor_estimate = Some((cursor.x as f32, cursor.y as f32));
        self.pointer_activation =
            Some(cx.observe_window_activation(window, |session, window, cx| {
                if !window.is_window_active() && session.release_pointer() {
                    cx.notify();
                }
            }));
        true
    }

    pub(super) fn release_pointer(&mut self) -> bool {
        self.pointer_activation = None;
        self.relative_cursor_estimate = None;
        self.local_pointer_position = None;
        if self.pointer_capture.take().is_none() {
            return false;
        }
        self.state.set_pointer_captured(false);
        let pressed = std::mem::take(&mut self.pressed_mouse_buttons);
        for button in pressed {
            self.send_request(RemoteDesktopHelperRequest::MouseButton {
                button,
                state: RemoteDesktopMouseButtonState::Released,
            });
        }
        true
    }

    pub(super) fn handle_mouse_button(
        &mut self,
        position: Point<Pixels>,
        button: RemoteDesktopMouseButton,
        state: RemoteDesktopMouseButtonState,
    ) -> bool {
        if self.state.pointer_mode() == RemoteDesktopPointerMode::Relative {
            if !self.pointer_is_captured() {
                return false;
            }
            match state {
                RemoteDesktopMouseButtonState::Pressed => {
                    self.pressed_mouse_buttons.insert(button);
                }
                RemoteDesktopMouseButtonState::Released => {
                    self.pressed_mouse_buttons.remove(&button);
                }
            }
            self.send_request(RemoteDesktopHelperRequest::MouseButton { button, state });
            return true;
        }
        let Some(point) = self.map_pointer_position(position) else {
            return false;
        };
        match state {
            RemoteDesktopMouseButtonState::Pressed => {
                self.pressed_mouse_buttons.insert(button);
            }
            RemoteDesktopMouseButtonState::Released => {
                self.pressed_mouse_buttons.remove(&button);
            }
        }
        self.send_request(RemoteDesktopHelperRequest::MouseMove {
            x: point.x,
            y: point.y,
        });
        self.send_request(RemoteDesktopHelperRequest::MouseButton { button, state });
        true
    }

    pub(super) fn release_mouse_button_out(&mut self, button: RemoteDesktopMouseButton) -> bool {
        self.interrupt_gesture();
        if !self.pressed_mouse_buttons.remove(&button) {
            return false;
        }
        // Releases outside the framebuffer must still reach the server.
        self.send_request(RemoteDesktopHelperRequest::MouseButton {
            button,
            state: RemoteDesktopMouseButtonState::Released,
        });
        true
    }

    pub(super) fn handle_wheel(
        &mut self,
        position: Point<Pixels>,
        delta: &gpui::ScrollDelta,
    ) -> bool {
        if self.state.pointer_mode() == RemoteDesktopPointerMode::Relative {
            if !self.pointer_is_captured() {
                return false;
            }
            let wheel_delta =
                remote_desktop_wheel_delta_from_scroll(delta, &mut self.wheel_pixel_remainder);
            if let Some(delta) = wheel_delta {
                self.send_request(RemoteDesktopHelperRequest::Wheel { delta });
            }
            return true;
        }
        let Some(point) = self.map_pointer_position(position) else {
            return false;
        };
        let wheel_delta =
            remote_desktop_wheel_delta_from_scroll(delta, &mut self.wheel_pixel_remainder);
        self.send_request(RemoteDesktopHelperRequest::MouseMove {
            x: point.x,
            y: point.y,
        });
        if let Some(delta) = wheel_delta {
            self.send_request(RemoteDesktopHelperRequest::Wheel { delta });
        }
        true
    }

    fn handle_key(&mut self, keystroke: &gpui::Keystroke, state: RemoteDesktopKeyState) {
        let modifiers = keystroke.modifiers;
        self.sync_modifiers(modifiers);
        let RemoteDesktopModifierState {
            ctrl,
            alt,
            shift,
            meta,
        } = self.last_input_modifiers;
        let clear_text = should_clear_key_text(
            self.effective_modifier_preset(),
            (
                modifiers.control,
                modifiers.alt,
                modifiers.shift,
                modifiers.platform,
            ),
            (ctrl, alt, shift, meta),
        );
        self.send_request(RemoteDesktopHelperRequest::Key {
            key: RemoteDesktopKey {
                code: keystroke.key.clone(),
                text: if clear_text {
                    None
                } else {
                    keystroke.key_char.clone()
                },
                ctrl,
                alt,
                shift,
                meta,
            },
            state,
        });
    }

    pub fn sync_modifiers(&mut self, modifiers: gpui::Modifiers) {
        let (ctrl, alt, shift, meta) = self.effective_modifier_preset().remap_modifiers(
            modifiers.control,
            modifiers.alt,
            modifiers.shift,
            modifiers.platform,
        );
        let next = RemoteDesktopModifierState {
            ctrl,
            alt,
            shift,
            meta,
        };
        // GPUI reports modifiers separately. Only allow clearing prior remote state for a chord.
        if self.keys_menu.open && next != RemoteDesktopModifierState::default() {
            return;
        }
        self.interrupt_gesture();
        let previous = std::mem::replace(&mut self.last_input_modifiers, next);
        if previous == next {
            return;
        }
        for request in remote_desktop_modifier_sync_requests(previous, next) {
            self.send_request(request);
        }
    }

    pub fn sync_lock_keys(&mut self, capslock: gpui::Capslock) {
        if self.keys_menu.open {
            return;
        }
        let previous = self.last_lock_keys;
        let next = remote_desktop_lock_keys_with_capslock(previous, capslock);
        self.last_lock_keys = Some(next);
        if let Some(request) = remote_desktop_lock_key_sync_request(previous, next) {
            self.send_request(request);
        }
    }

    fn sync_lock_key_press(&mut self, keystroke: &gpui::Keystroke) {
        let previous = self.last_lock_keys;
        let Some(next) = remote_desktop_lock_keys_after_pressed_code(previous, &keystroke.key)
        else {
            return;
        };
        self.last_lock_keys = Some(next);
        if let Some(request) = remote_desktop_lock_key_sync_request(previous, next) {
            self.send_request(request);
        }
    }

    pub fn release_inputs(&mut self) {
        self.active_gesture = None;
        self.release_pointer();
        self.reset_keyboard_input();
        self.pressed_mouse_buttons.clear();
        self.wheel_pixel_remainder = remote_desktop_empty_wheel_delta();
        self.send_request(RemoteDesktopHelperRequest::ReleaseAllInputs);
    }

    pub(super) fn reset_keyboard_input(&mut self) {
        self.suppressed_mapped_keys.clear();
        self.last_input_modifiers = RemoteDesktopModifierState::default();
        self.last_lock_keys = None;
    }

    fn release_shortcut_modifiers(&mut self) {
        self.sync_modifiers(gpui::Modifiers::default());
    }

    pub fn send_control_shortcut(&mut self, code: &str) {
        let key = RemoteDesktopKey {
            code: code.to_string(),
            text: Some(code.to_string()),
            alt: false,
            ctrl: true,
            shift: false,
            meta: false,
        };
        self.send_request(RemoteDesktopHelperRequest::Key {
            key: key.clone(),
            state: RemoteDesktopKeyState::Pressed,
        });
        self.send_request(RemoteDesktopHelperRequest::Key {
            key,
            state: RemoteDesktopKeyState::Released,
        });
    }

    pub fn paste_from_system_clipboard(&mut self, cx: &App) {
        let revision = cx.clipboard_sequence_number();
        if let Some(item) = cx.read_from_clipboard() {
            self.paste_clipboard_item(item, revision);
        }
    }

    fn paste_clipboard_item(&mut self, item: ClipboardItem, revision: Option<u32>) {
        if let Some(paths) = remote_desktop_clipboard_paths_from_item(&item) {
            let files_enabled = self.provider.capabilities.clipboard_files
                && self.profile.session_options.clipboard.files
                && (self.profile.protocol != RemoteDesktopProtocol::Vnc
                    || self
                        .state
                        .snapshot()
                        .negotiated_capabilities
                        .as_ref()
                        .is_some_and(|capabilities| {
                            capabilities.vendor_file_upload == NegotiatedCapabilityStatus::Supported
                        }));
            if files_enabled {
                if self.profile.protocol == RemoteDesktopProtocol::Rdp {
                    let fingerprint = (CLIPBOARD_KIND_FILES, gpui::hash(&paths), revision);
                    if self.last_synced_clipboard != Some(fingerprint) {
                        self.last_synced_clipboard = Some(fingerprint);
                        self.send_request(RemoteDesktopHelperRequest::ClipboardFiles {
                            transfer_id: uuid::Uuid::new_v4().to_string(),
                            paths,
                        });
                    }
                    self.send_control_shortcut("v");
                } else {
                    // VNC file paste is an explicit upload; never suppress retries by clipboard fingerprint.
                    self.send_request(RemoteDesktopHelperRequest::ClipboardFiles {
                        transfer_id: uuid::Uuid::new_v4().to_string(),
                        paths,
                    });
                }
            }
            // External paths cannot fall through to text injection because
            // that would bypass the file-redirection consent boundary.
            return;
        }

        let binary_clipboard_enabled = self.provider.capabilities.clipboard_data
            && self.profile.session_options.clipboard.images
            && (self.profile.protocol != RemoteDesktopProtocol::Vnc
                || self
                    .state
                    .snapshot()
                    .negotiated_capabilities
                    .as_ref()
                    .is_some_and(|capabilities| {
                        capabilities.extended_clipboard == NegotiatedCapabilityStatus::Supported
                            && capabilities
                                .extended_clipboard_formats
                                .iter()
                                .any(|format| format == "dib-v5")
                    }));
        if binary_clipboard_enabled
            && let Some(data) = remote_desktop_clipboard_data_from_item(&item)
        {
            let fingerprint = (
                CLIPBOARD_KIND_IMAGE,
                gpui::hash(&(data.format, &data.bytes)),
                revision,
            );
            if self.last_synced_clipboard != Some(fingerprint) {
                self.last_synced_clipboard = Some(fingerprint);
                self.send_request(RemoteDesktopHelperRequest::ClipboardData { data });
            }
            self.send_control_shortcut("v");
            return;
        }

        if !self.provider.capabilities.clipboard_text
            || !self.profile.session_options.clipboard.text
        {
            return;
        }
        let Some(text) = item.text() else {
            return;
        };
        if text.is_empty() {
            return;
        }
        if self.profile.protocol == RemoteDesktopProtocol::Rdp {
            self.last_synced_clipboard = Some((CLIPBOARD_KIND_TEXT, gpui::hash(&text), revision));
            self.send_request(RemoteDesktopHelperRequest::PasteText { text: text.into() });
        } else if self.profile.protocol == RemoteDesktopProtocol::Spice {
            let fingerprint = (CLIPBOARD_KIND_TEXT, gpui::hash(&text), revision);
            if self.last_synced_clipboard != Some(fingerprint) {
                self.last_synced_clipboard = Some(fingerprint);
                self.send_request(RemoteDesktopHelperRequest::ClipboardText { text });
            }
            self.send_control_shortcut("v");
        } else {
            self.send_request(RemoteDesktopHelperRequest::ClipboardText { text: text.clone() });
            self.send_request(RemoteDesktopHelperRequest::Text { text });
        }
    }
}

#[cfg(test)]
mod clipboard_tests {
    use super::*;
    use gpui::{AppContext, FocusHandle, ModifiersChangedEvent, TestAppContext};

    fn key_request(
        code: &str,
        state: RemoteDesktopKeyState,
        ctrl: bool,
        alt: bool,
    ) -> RemoteDesktopHelperRequest {
        RemoteDesktopHelperRequest::Key {
            key: RemoteDesktopKey {
                code: code.into(),
                text: None,
                ctrl,
                alt,
                shift: false,
                meta: false,
            },
            state,
        }
    }

    fn test_shortcut(
        key: &gpui::Keystroke,
        action: &str,
        _: &serde_json::Map<String, serde_json::Value>,
    ) -> bool {
        let expected = if action == "remoteDesktop.paste" {
            "v"
        } else {
            "c"
        };
        key.key == expected
            && !key.modifiers.alt
            && !key.modifiers.shift
            && if cfg!(target_os = "macos") {
                key.modifiers.platform
            } else {
                key.modifiers.control
            }
    }

    struct RemoteKeyboardWindow {
        session: Entity<RemoteDesktopSessionEntity>,
        focus: FocusHandle,
        surface_focus: FocusHandle,
    }

    impl Render for RemoteKeyboardWindow {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            remote_desktop_keyboard_capture(
                div()
                    .id("remote-keyboard-window")
                    .size_full()
                    .track_focus(&self.focus)
                    .child(div().size_full().track_focus(&self.surface_focus)),
                self.session.clone(),
                serde_json::Map::new(),
                test_shortcut,
            )
        }
    }

    #[gpui::test]
    fn remote_window_routes_keyboard_and_clipboard_to_its_own_session(cx: &mut TestAppContext) {
        use RemoteDesktopKeyState::{Pressed, Released};

        let mut windows = Vec::new();
        for protocol in [RemoteDesktopProtocol::Rdp, RemoteDesktopProtocol::Vnc] {
            let (tx, rx) = mpsc::channel();
            let handle = cx.add_window(|window, cx| {
                let provider = builtin_preview_provider_registry()
                    .unwrap()
                    .get_for_protocol(protocol)
                    .cloned()
                    .unwrap();
                let session = cx.new(|_| {
                    let mut session = RemoteDesktopSessionEntity::new(
                        TabId(if protocol == RemoteDesktopProtocol::Rdp {
                            71
                        } else {
                            72
                        }),
                        preview_remote_desktop_profile(protocol),
                        provider,
                        None,
                        std::path::PathBuf::new(),
                        RemoteDesktopFrameDeliverySlot::new(),
                        window.window_handle(),
                    );
                    session.worker = Some(RemoteDesktopWorkerOwner::new(tx, thread::spawn(|| {})));
                    session
                });
                session.update(cx, |session, cx| {
                    let macos = cfg!(target_os = "macos");
                    let custom_mappings = ["c", "v"].map(|key| RemoteDesktopKeyMappingRule {
                        id: key.into(),
                        local: RemoteDesktopLocalShortcut {
                            key: key.into(),
                            ctrl: !macos,
                            meta: macos,
                            ..Default::default()
                        },
                        remote_codes: vec!["Tab".into()],
                        enabled: true,
                        label: String::new(),
                    });
                    session.set_keyboard_settings(
                        RemoteDesktopKeyboardSettings {
                            modifier_preset: RemoteDesktopModifierPreset::SwapCommandControl,
                            custom_mappings: custom_mappings.into(),
                        },
                        cx,
                    );
                });
                let focus = cx.focus_handle();
                let surface_focus = cx.focus_handle();
                window.focus(&surface_focus, cx);
                RemoteKeyboardWindow {
                    session,
                    focus,
                    surface_focus,
                }
            });
            let window = gpui::VisualTestContext::from_window(handle.into(), cx);
            windows.push((window, rx, protocol));
        }
        for index in 0..windows.len() {
            let (window, rx, protocol) = &mut windows[index];
            let stroke = gpui::Keystroke::parse("a").unwrap();
            window.simulate_event(KeyDownEvent {
                keystroke: stroke.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            window.simulate_event(KeyUpEvent { keystroke: stroke });
            window.simulate_event(ModifiersChangedEvent {
                modifiers: gpui::Modifiers {
                    shift: true,
                    ..Default::default()
                },
                ..Default::default()
            });
            window.simulate_event(ModifiersChangedEvent::default());
            let mut keys = Vec::new();
            let mut lock_states = Vec::new();
            for request in rx.try_iter() {
                match request {
                    RemoteDesktopHelperRequest::Key { key, state } => keys.push((key.code, state)),
                    RemoteDesktopHelperRequest::SynchronizeLockKeys { keys } => {
                        lock_states.push(keys.caps_lock)
                    }
                    _ => panic!("unexpected remote input request"),
                }
            }
            assert_eq!(
                keys,
                vec![
                    ("a".into(), RemoteDesktopKeyState::Pressed),
                    ("a".into(), RemoteDesktopKeyState::Released),
                    ("ShiftLeft".into(), RemoteDesktopKeyState::Pressed),
                    ("ShiftLeft".into(), RemoteDesktopKeyState::Released),
                ]
            );
            assert_eq!(lock_states, vec![false]);
            window.update(|_, app| {
                app.write_to_clipboard(ClipboardItem::new_string("remote paste".into()))
            });
            let paste = gpui::Keystroke::parse(if cfg!(target_os = "macos") {
                "cmd-v"
            } else {
                "ctrl-v"
            })
            .unwrap();
            let mapped = if cfg!(target_os = "macos") {
                "ControlLeft"
            } else {
                "MetaLeft"
            };
            let mut copy = paste.clone();
            copy.key = "c".into();
            window.simulate_event(ModifiersChangedEvent {
                modifiers: copy.modifiers,
                ..Default::default()
            });
            window.simulate_event(KeyDownEvent {
                keystroke: copy.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            window.simulate_event(KeyUpEvent { keystroke: copy });
            let copy_request = |state| RemoteDesktopHelperRequest::Key {
                key: RemoteDesktopKey {
                    code: "c".into(),
                    text: Some("c".into()),
                    alt: false,
                    ctrl: true,
                    shift: false,
                    meta: false,
                },
                state,
            };
            assert_eq!(
                rx.try_iter().collect::<Vec<_>>(),
                [
                    key_request(mapped, Pressed, false, false),
                    key_request(mapped, Released, false, false),
                    copy_request(Pressed),
                    copy_request(Released),
                ],
            );
            window.simulate_event(ModifiersChangedEvent::default());
            window.simulate_event(ModifiersChangedEvent {
                modifiers: paste.modifiers,
                ..Default::default()
            });
            window.simulate_event(KeyDownEvent {
                keystroke: paste.clone(),
                is_held: false,
                prefer_character_input: false,
            });
            window.simulate_event(KeyUpEvent { keystroke: paste });
            let mut expected = vec![
                key_request(mapped, Pressed, false, false),
                key_request(mapped, Released, false, false),
            ];
            match protocol {
                RemoteDesktopProtocol::Rdp => {
                    expected.push(RemoteDesktopHelperRequest::PasteText {
                        text: "remote paste".into(),
                    })
                }
                RemoteDesktopProtocol::Spice => unreachable!("test covers the bundled previews"),
                RemoteDesktopProtocol::Vnc => {
                    expected.push(RemoteDesktopHelperRequest::ClipboardText {
                        text: "remote paste".into(),
                    });
                    expected.push(RemoteDesktopHelperRequest::Text {
                        text: "remote paste".into(),
                    });
                }
            }
            assert!(
                rx.try_iter().collect::<Vec<_>>() == expected,
                "unexpected {protocol:?} paste requests"
            );
            assert!(
                windows[1 - index].1.try_recv().is_err(),
                "input leaked to another window"
            );
        }
    }

    struct ClipboardTestWindow;
    impl Render for ClipboardTestWindow {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div()
        }
    }

    fn keyboard_session(
        cx: &mut TestAppContext,
        protocol: RemoteDesktopProtocol,
    ) -> (
        Entity<RemoteDesktopSessionEntity>,
        mpsc::Receiver<RemoteDesktopHelperRequest>,
    ) {
        let window = cx.add_window(|_, _| ClipboardTestWindow);
        let (tx, rx) = mpsc::channel();
        // SPICE has no bundled preview. Only the session's request channel runs here.
        use oxideterm_remote_desktop::builtin_preview_provider_manifest;
        let provider = match protocol {
            RemoteDesktopProtocol::Spice => RemoteDesktopProviderManifest {
                protocol,
                id: protocol.provider_id().into(),
                ..builtin_preview_provider_manifest(RemoteDesktopProtocol::Rdp).unwrap()
            },
            _ => builtin_preview_provider_manifest(protocol).unwrap(),
        };
        let session = cx.new(|_| {
            let mut session = RemoteDesktopSessionEntity::new(
                TabId(73),
                preview_remote_desktop_profile(protocol),
                provider,
                None,
                PathBuf::new(),
                RemoteDesktopFrameDeliverySlot::new(),
                window.into(),
            );
            session.worker = Some(RemoteDesktopWorkerOwner::new(tx, thread::spawn(|| {})));
            session.state.apply_event(RemoteDesktopHelperEvent::Status {
                status: RemoteDesktopSessionStatus::Connected,
                message: None,
            });
            session
        });
        (session, rx)
    }

    fn down(key: &str) -> KeyDownEvent {
        KeyDownEvent {
            keystroke: gpui::Keystroke::parse(key).unwrap(),
            is_held: false,
            prefer_character_input: false,
        }
    }

    #[gpui::test]
    fn command_and_control_share_one_remote_press_until_release_or_preset_change(
        cx: &mut TestAppContext,
    ) {
        use RemoteDesktopKeyState::{Pressed, Released};
        use RemoteDesktopModifierPreset::{MacCommandToControl, Passthrough};

        let (session, rx) = keyboard_session(cx, RemoteDesktopProtocol::Rdp);
        session.update(cx, |session, cx| {
            session.set_keyboard_settings(
                RemoteDesktopKeyboardSettings {
                    modifier_preset: MacCommandToControl,
                    ..Default::default()
                },
                cx,
            );
            let overrides = serde_json::Map::new();
            let mut event = down("a");
            event.keystroke.modifiers.platform = true;
            event.keystroke.key_char = Some("a".into());
            let cmd = event.keystroke.modifiers;
            session.forward_key_down(&event, &overrides, test_shortcut, cx);
            session.forward_key_up(
                &KeyUpEvent {
                    keystroke: event.keystroke,
                },
                &overrides,
                test_shortcut,
            );
            session.sync_modifiers(gpui::Modifiers {
                control: true,
                ..cmd
            });
            session.sync_modifiers(gpui::Modifiers {
                control: true,
                ..Default::default()
            });
            assert_eq!(
                rx.try_iter().collect::<Vec<_>>(),
                [
                    key_request("ControlLeft", Pressed, false, false),
                    key_request("a", Pressed, true, false),
                    key_request("a", Released, true, false),
                ],
            );
            session.sync_modifiers(gpui::Modifiers::default());
            session.sync_modifiers(cmd);
            session.set_session_modifier_preset(Some(Passthrough), cx);
            assert_eq!(
                rx.try_iter().collect::<Vec<_>>(),
                [
                    key_request("ControlLeft", Released, false, false),
                    key_request("ControlLeft", Pressed, false, false),
                    key_request("ControlLeft", Released, false, false),
                ],
            );
        });
    }

    fn shift_release_and_ctrl_alt_delete() -> [RemoteDesktopHelperRequest; 7] {
        use RemoteDesktopKeyState::{Pressed, Released};
        [
            key_request("ShiftLeft", Released, false, false),
            key_request("ControlLeft", Pressed, true, false),
            key_request("AltLeft", Pressed, true, true),
            key_request("Delete", Pressed, true, true),
            key_request("Delete", Released, true, true),
            key_request("AltLeft", Released, true, false),
            key_request("ControlLeft", Released, false, false),
        ]
    }

    #[gpui::test]
    fn mapped_chords_consume_repeats_and_releases_but_muted_rules_forward_input(
        cx: &mut TestAppContext,
    ) {
        use RemoteDesktopKeyState::{Pressed, Released};
        use RemoteDesktopProtocol::{Rdp, Spice, Vnc};

        for protocol in [Rdp, Spice, Vnc] {
            let (session, rx) = keyboard_session(cx, protocol);
            session.update(cx, |session, cx| {
                let settings = serde_json::from_str(
                    r#"{
                    "modifierPreset":"swap-command-control",
                    "customMappings":[
                        {"id":"secure","local":{"ctrl":true,"shift":true,"key":"del"},
                         "remoteCodes":["ControlLeft","AltLeft","Delete"]},
                        {"id":"pause","local":{"key":"KeyP"},"remoteCodes":["Pause"]}
                    ]
                }"#,
                )
                .unwrap();
                session.set_keyboard_settings(settings, cx);
                let overrides = serde_json::Map::new();
                session.sync_modifiers(gpui::Modifiers {
                    shift: true,
                    ..Default::default()
                });
                let event = down("ctrl-shift-delete");
                session.forward_key_down(&event, &overrides, test_shortcut, cx);
                session.toggle_session_mapping_rule("secure", cx);
                let mut repeat = down("delete");
                repeat.is_held = true;
                session.forward_key_down(&repeat, &overrides, test_shortcut, cx);
                session.forward_key_up(
                    &KeyUpEvent {
                        keystroke: repeat.keystroke,
                    },
                    &overrides,
                    test_shortcut,
                );
                let mut expected = vec![key_request("ShiftLeft", Pressed, false, false)];
                expected.extend(shift_release_and_ctrl_alt_delete());
                assert_eq!(rx.try_iter().collect::<Vec<_>>(), expected, "{protocol:?}");

                session.forward_key_down(&event, &overrides, test_shortcut, cx);
                session.forward_key_up(
                    &KeyUpEvent {
                        keystroke: event.keystroke,
                    },
                    &overrides,
                    test_shortcut,
                );
                let delete = |state| RemoteDesktopHelperRequest::Key {
                    key: RemoteDesktopKey {
                        code: "delete".into(),
                        text: None,
                        ctrl: false,
                        alt: false,
                        shift: true,
                        meta: true,
                    },
                    state,
                };
                assert_eq!(
                    rx.try_iter().collect::<Vec<_>>(),
                    [
                        key_request("ShiftLeft", Pressed, false, false),
                        key_request("MetaLeft", Pressed, false, false),
                        delete(Pressed),
                        delete(Released),
                    ],
                );
                session.sync_modifiers(gpui::Modifiers::default());
                let pause = down("p");
                session.forward_key_down(&pause, &overrides, test_shortcut, cx);
                session.forward_key_up(
                    &KeyUpEvent {
                        keystroke: pause.keystroke,
                    },
                    &overrides,
                    test_shortcut,
                );
                let mut expected = vec![
                    key_request("ShiftLeft", Released, false, false),
                    key_request("MetaLeft", Released, false, false),
                ];
                if protocol == Vnc {
                    expected.push(key_request("Pause", Pressed, false, false));
                    expected.push(key_request("Pause", Released, false, false));
                }
                assert_eq!(rx.try_iter().collect::<Vec<_>>(), expected, "{protocol:?}");
            });
        }
    }

    #[gpui::test]
    fn send_keys_isolates_chords_and_rejects_unavailable_input(cx: &mut TestAppContext) {
        use RemoteDesktopKeyState::{Pressed, Released};
        use RemoteDesktopProtocol::{Rdp, Spice, Vnc};
        use RemoteDesktopSessionStatus::{Connecting, Disconnected, Failed, Idle, Reconnecting};

        let key = key_request;
        let preset = SPECIAL_KEY_PRESETS
            .iter()
            .find(|p| p.id == "ctrl_alt_del")
            .unwrap();
        for protocol in [Vnc, Rdp, Spice] {
            let (session, rx) = keyboard_session(cx, protocol);
            session.update(cx, |session, _| {
                session.sync_modifiers(gpui::Modifiers {
                    shift: true,
                    ..Default::default()
                });
                session.keys_menu.toggle();
                assert!(!session.send_key_chord(&[]));
                assert!(!session.send_key_chord(&["ControlLeft", "Unknown"]));
                session.profile.read_only = true;
                assert!(!session.send_key_chord(preset.codes));
                session.profile.read_only = false;
                assert_eq!(
                    rx.try_iter().collect::<Vec<_>>(),
                    [key("ShiftLeft", Pressed, false, false)],
                    "{protocol:?}: rejected input must not release local modifiers"
                );

                assert!(session.send_key_chord(preset.codes));
                assert_eq!(
                    rx.try_iter().collect::<Vec<_>>(),
                    shift_release_and_ctrl_alt_delete(),
                    "{protocol:?}"
                );
                assert_eq!(
                    session.last_input_modifiers,
                    RemoteDesktopModifierState::default()
                );

                assert_eq!(session.send_key_chord(&["Pause"]), protocol == Vnc);
                if protocol == Vnc {
                    assert_eq!(
                        rx.try_iter().collect::<Vec<_>>(),
                        [
                            key("Pause", Pressed, false, false),
                            key("Pause", Released, false, false)
                        ]
                    );
                } else {
                    assert!(rx.try_recv().is_err(), "{protocol:?}: Pause leaked");
                }
                for status in [Idle, Connecting, Disconnected, Reconnecting, Failed] {
                    session.state.apply_event(RemoteDesktopHelperEvent::Status {
                        status,
                        message: None,
                    });
                    assert!(
                        !session.send_key_chord(preset.codes),
                        "{protocol:?} {status:?}"
                    );
                    assert!(rx.try_recv().is_err(), "{protocol:?} {status:?}");
                }
            });
        }
    }

    #[gpui::test]
    fn send_keys_menu_blocks_keyboard_and_consumes_escape_dismissal(cx: &mut TestAppContext) {
        let (session, rx) = keyboard_session(cx, RemoteDesktopProtocol::Vnc);
        session.update(cx, |session, cx| {
            let overrides = serde_json::Map::new();
            session.keys_menu.toggle();
            session
                .keys_menu
                .set_page(RemoteDesktopKeysMenuPage::Custom);
            session.sync_modifiers(gpui::Modifiers {
                shift: true,
                ..Default::default()
            });
            session.sync_lock_keys(gpui::Capslock { on: true });
            for name in ["a", "escape"] {
                let event = down(name);
                session.forward_key_down(&event, &overrides, test_shortcut, cx);
                session.forward_key_up(
                    &KeyUpEvent {
                        keystroke: event.keystroke,
                    },
                    &overrides,
                    test_shortcut,
                );
                assert_eq!(session.keys_menu.open, name != "escape");
                assert!(rx.try_recv().is_err(), "menu leaked input for {name}");
            }
            assert_eq!(session.keys_menu.page, RemoteDesktopKeysMenuPage::Main);
            session.forward_key_down(&down("escape"), &overrides, test_shortcut, cx);
            assert!(matches!(
                rx.try_recv().unwrap(),
                RemoteDesktopHelperRequest::Key { key, state: RemoteDesktopKeyState::Pressed }
                    if key.code == "escape"
            ));
        });
    }

    #[gpui::test]
    fn send_keys_menu_outside_click_restores_focus_and_syncs_lock_keys(cx: &mut TestAppContext) {
        struct PanelRoot(Entity<RemoteDesktopPanelView>);
        impl Render for PanelRoot {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                self.0.clone()
            }
        }

        let (session, rx) = keyboard_session(cx, RemoteDesktopProtocol::Rdp);
        let desktops = cx.new(|_| RemoteDesktopWorkspaceEntity::new());
        let handle = session.read_with(cx, |session, _| session.window_handle);
        let mut window = gpui::VisualTestContext::from_window(handle, cx);
        window.update(|window, app| {
            let target = session.downgrade();
            RemoteDesktopPanelView::mount(
                &session,
                &desktops,
                |_| {
                    Some(RemoteDesktopPanelAppearance {
                        tokens: oxideterm_theme::default_tokens(),
                        i18n: oxideterm_i18n::I18n::new(oxideterm_i18n::Locale::En),
                        has_background: false,
                        corner_insets: Default::default(),
                    })
                },
                |_| SharedString::default(),
                move |action, _, app| {
                    if let DesktopWindowAction::FocusKeyboard(tab_id) = action {
                        // The workspace synchronously updates the same session on focus.
                        target
                            .update(app, |session, _| {
                                assert_eq!(tab_id, session.tab_id);
                                assert!(!session.keys_menu.open);
                                session.sync_lock_keys(gpui::Capslock { on: true });
                            })
                            .unwrap();
                    }
                },
                app,
            );
            session.update(app, |session, cx| session.toggle_keys_menu(cx));
            let panel = session.read(app).panel().unwrap();
            window.replace_root(app, |_, _| PanelRoot(panel));
        });
        window.run_until_parked();
        assert!(session.read_with(cx, |session, _| session.keys_menu.open));
        window.simulate_mouse_down(
            gpui::point(px(8.0), px(8.0)),
            gpui::MouseButton::Left,
            gpui::Modifiers::default(),
        );
        assert_eq!(
            rx.try_iter()
                .filter_map(|request| match request {
                    RemoteDesktopHelperRequest::SynchronizeLockKeys { keys } =>
                        Some(keys.caps_lock),
                    _ => None,
                })
                .collect::<Vec<_>>(),
            [true]
        );
    }

    #[gpui::test]
    fn rdp_paste_sends_one_clipboard_transaction_and_respects_text_permission(
        cx: &mut TestAppContext,
    ) {
        let window = cx.add_window(|_window, _cx| ClipboardTestWindow);
        let provider = builtin_preview_provider_registry()
            .unwrap()
            .get_for_protocol(RemoteDesktopProtocol::Rdp)
            .cloned()
            .unwrap();
        let mut session = RemoteDesktopSessionEntity::new(
            TabId(71),
            preview_remote_desktop_profile(RemoteDesktopProtocol::Rdp),
            provider,
            None,
            std::path::PathBuf::new(),
            RemoteDesktopFrameDeliverySlot::new(),
            window.into(),
        );
        let (tx, rx) = mpsc::channel();
        session.worker = Some(RemoteDesktopWorkerOwner::new(tx, thread::spawn(|| {})));
        let text = "code\n\t中文🦀\r\n".repeat(512);
        session.paste_clipboard_item(ClipboardItem::new_string(text.clone()), None);
        match rx.try_recv().unwrap() {
            RemoteDesktopHelperRequest::PasteText { text: received } => {
                assert_eq!(received.expose_secret(), text)
            }
            _ => panic!("RDP paste must use a single clipboard transaction"),
        }
        assert!(
            rx.try_recv().is_err(),
            "paste must not also inject keyboard text"
        );
        session.profile.session_options.clipboard.text = false;
        session.paste_clipboard_item(ClipboardItem::new_string("blocked".to_string()), None);
        assert!(
            rx.try_recv().is_err(),
            "disabled clipboard text must not be sent"
        );
    }
}
