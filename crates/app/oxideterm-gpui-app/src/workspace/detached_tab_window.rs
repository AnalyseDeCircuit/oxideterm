use super::*;

pub(super) struct DetachedTabWindow {
    pub(super) session: Entity<WorkspaceApp>,
    tab_id: TabId,
    entry_handoff_origin: Option<TabWindowHandoffOrigin>,
    entry_handoff_duration: Duration,
    focus_handle: FocusHandle,
    ready: bool,
    native_style: window_shell::WorkspaceWindowNativeStyle,
    background: Entity<window_shell::WorkspaceWindowBackgroundEntity>,
    _session_observation: Subscription,
    _background_observation: Subscription,
    _close_subscription: Subscription,
    _visibility_subscription: Subscription,
    _activation_subscription: Subscription,
}

impl DetachedTabWindow {
    pub(super) fn new(
        session: Entity<WorkspaceApp>,
        tab_id: TabId,
        mount_id: tabs::TabMountId,
        window_registration: window_registry::WindowRegistration,
        entry_handoff_origin: Option<TabWindowHandoffOrigin>,
        entry_handoff_duration: Duration,
        background_cache_byte_limit: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let background = window_shell::WorkspaceWindowBackgroundEntity::with_byte_limit(
            background_cache_byte_limit,
            cx,
        );
        let session_observation = window_shell::observe_window_session(&session, cx);
        let background_observation = window_shell::observe_window_background(&background, cx);
        let session_on_close = session.clone();
        window.on_window_should_close(cx, move |window, cx| {
            session_on_close.update(cx, |session, cx| {
                !session.guard_sqlite_close(tab_id, true, window, cx)
                    && !session.guard_detached_knowledge_window_close(tab_id, window, cx)
            })
        });
        let session_on_close = session.clone();
        cx.on_next_frame(window, |detached, _window, cx| {
            detached.ready = true;
            if detached.entry_handoff_origin.is_some() && !detached.entry_handoff_duration.is_zero()
            {
                let delay = detached.entry_handoff_duration;
                // The relay is a bounded visual snapshot. Drop it after the
                // one-shot transition so detached windows retain no stale state.
                cx.spawn(async move |weak, cx| {
                    Timer::after(delay).await;
                    let _ = weak.update(cx, |detached, cx| {
                        detached.entry_handoff_origin = None;
                        cx.notify();
                    });
                })
                .detach();
            }
            cx.notify();
        });
        // The detached native window owns this tab consumer. Releasing the
        // window closes that tab while shared node-owned transports stay live.
        let close_subscription =
            window_shell::observe_window_close(window, cx, move |window_id, cx| {
                session_on_close.update(cx, |session, cx| {
                    session.finish_settings_slider_drag(cx);
                    session.release_detached_tab_window(
                        tab_id,
                        mount_id,
                        window_registration,
                        window_id,
                        cx,
                    );
                });
            });

        let activation_subscription = cx.observe_window_activation(window, |this, window, cx| {
            if !window.is_window_active() {
                this.session
                    .update(cx, |session, cx| session.finish_settings_slider_drag(cx));
            }
        });
        let session_on_visibility = session.clone();
        let visibility_subscription =
            window.observe_window_visibility(move |visibility, window, cx| {
                let window_id = window.window_handle().window_id();
                session_on_visibility.update(cx, |session, cx| {
                    session.handle_window_visibility_change(window_id, visibility.is_visible(), cx);
                });
            });

        Self {
            session,
            tab_id,
            entry_handoff_origin,
            entry_handoff_duration,
            focus_handle,
            ready: false,
            native_style: window_shell::WorkspaceWindowNativeStyle::unapplied(),
            background,
            _session_observation: session_observation,
            _background_observation: background_observation,
            _close_subscription: close_subscription,
            _visibility_subscription: visibility_subscription,
            _activation_subscription: activation_subscription,
        }
    }
}

fn handle_detached_ime_text_keys(
    session: &mut WorkspaceApp,
    event: &KeyDownEvent,
    window: &Window,
    cx: &mut Context<WorkspaceApp>,
) -> Option<bool> {
    if session.defer_active_ime_key(&event.keystroke, window, cx) {
        return Some(false);
    }
    if session.handle_active_text_input_edit_shortcut(&event.keystroke, cx)
        || session.handle_active_text_input_delete_selection(&event.keystroke, cx)
        || session.handle_active_text_input_newline(&event.keystroke, cx)
        || session.handle_active_text_input_transpose(&event.keystroke, cx)
        || session.handle_active_text_input_navigation(&event.keystroke, cx)
    {
        return Some(true);
    }
    None
}

impl Focusable for DetachedTabWindow {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for DetachedTabWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab_id = self.tab_id;
        let entry_handoff_origin = self.entry_handoff_origin;
        let content = if self.ready {
            // Native style reads and updates the shared session, so it must
            // remain behind the same next-frame gate as detached content.
            self.native_style.apply(&self.session, false, window, cx);
            let content = self.session.update(cx, |session, cx| {
                session.render_detached_tab_window(
                    tab_id,
                    entry_handoff_origin,
                    &self.background,
                    window,
                    cx,
                )
            });
            window_shell::render_resizable_window_content(content, &self.session, window, cx)
        } else {
            // GPUI draws before the open task returns a handle. Wait for the
            // workspace to commit the mount before reading detached content.
            div().size_full().bg(rgb(0x0b0d12)).into_any_element()
        };

        div()
            .id(("detached-tab-window", tab_id.0))
            .size_full()
            .relative()
            .track_focus(&self.focus_handle)
            .on_mouse_move(cx.listener(|detached, event: &MouseMoveEvent, window, cx| {
                detached.session.update(cx, |session, cx| {
                    session.update_file_manager_bookmarks_resize(event, window, cx);
                    session.update_settings_slider_drag(event, window, cx);
                    session.update_ime_selection_drag_from_mouse_move(event, window, cx);
                    session.update_detached_tab_return_drag(detached.tab_id, event, window, cx);
                    if session.split_drag_belongs_to_tab(detached.tab_id) {
                        session.update_split_drag(event, window, cx);
                    }
                });
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|detached, _event: &MouseDownEvent, window, cx| {
                    detached.session.update(cx, |session, cx| {
                        session
                            .dismiss_transient_workspace_overlays_from_outside_pointer(window, cx);
                        session.blur_text_inputs(cx);
                        session.clear_read_only_ime_selection(cx);
                    });
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|detached, event: &MouseUpEvent, window, cx| {
                    detached.session.update(cx, |session, cx| {
                        session.finish_file_manager_bookmarks_resize(
                            window.window_handle().window_id(),
                            cx,
                        );
                        session.finish_settings_slider_drag(cx);
                        session.finish_ime_selection_drag(cx);
                        session.finish_detached_tab_return_drag(detached.tab_id, event, window, cx);
                        if session.split_drag_belongs_to_tab(detached.tab_id) {
                            session.finish_split_drag(cx);
                        }
                    });
                }),
            )
            .capture_key_down(cx.listener(|detached, event: &KeyDownEvent, window, cx| {
                let handled = detached.session.update(cx, |session, cx| {
                    if event.keystroke.key == "escape"
                        && session.cancel_file_manager_bookmarks_resize(
                            window.window_handle().window_id(),
                            cx,
                        )
                    {
                        return true;
                    }
                    if event.keystroke.key == "escape" && session.cancel_tab_merge_drag(cx) {
                        return true;
                    }
                    let window_id = window.window_handle().window_id();
                    if session.app_lock.locked {
                        return false;
                    }
                    if session.tab_host.read(cx).detached_close_dialog() == Some(detached.tab_id) {
                        session.handle_tab_close_confirm_key(event, window, cx);
                        return true;
                    }
                    if session
                        .tab_host
                        .read(cx)
                        .panes()
                        .values()
                        .any(|pane| pane.read(cx).paste_editor_focused(window, cx))
                    {
                        return false;
                    }
                    let page = session.tab_host.read(cx).focused_page_id(detached.tab_id);
                    let kind = session.tab_by_id(page, cx).map(|tab| tab.kind.clone());
                    let _sftp_scope = (kind == Some(TabKind::Sftp))
                        .then(|| session.enter_sftp_surface(sftp::SftpSurfaceId::Tab(page)));
                    let _forward_scope = (kind == Some(TabKind::Forwards))
                        .then(|| session.enter_forwarding_page(page, cx));

                    if session
                        .mermaid_zoom
                        .as_ref()
                        .is_some_and(|state| state.window_id == window_id)
                    {
                        if event.keystroke.key == "escape" {
                            session.mermaid_zoom = None;
                            cx.notify();
                        }
                        return true;
                    }
                    if session.audit.read(cx).owns_keyboard(window)
                        || session.plugin_preview_owns_keyboard(window, cx)
                    {
                        return false;
                    }
                    if session.search_editor_focused(window, cx) {
                        return session.handle_search_editor_key(event, window, cx);
                    }
                    if !session.app_lock.locked
                        && let Some(pane_id) = session
                            .tab_by_id(detached.tab_id, cx)
                            .and_then(|tab| tab.active_pane_id)
                    {
                        let input = session.active_ime_target_for_window(window_id, cx);
                        if input.is_none()
                            && crate::keybindings::keystroke_matches_action(
                                &event.keystroke,
                                "terminal.search",
                                &session.settings_store.settings().keybindings.overrides,
                            )
                        {
                            session.open_search_for_pane(pane_id, window, cx);
                            return true;
                        }
                    }
                    if !session.app_lock.locked
                        && crate::keybindings::keystroke_matches_action(
                            &event.keystroke,
                            "terminal.aiPanel",
                            &session.settings_store.settings().keybindings.overrides,
                        )
                    {
                        session.toggle_terminal_ai_inline_panel(window, cx);
                        return true;
                    }
                    if session.active_ime_target_for_window(window_id, cx)
                        == Some(super::ime::WorkspaceImeTarget::AiInlinePrompt)
                    {
                        if session.defer_active_ime_key(&event.keystroke, window, cx) {
                            return false;
                        }
                        if session.handle_active_text_input_edit_shortcut(&event.keystroke, cx)
                            || session
                                .handle_active_text_input_delete_selection(&event.keystroke, cx)
                            || session.handle_active_text_input_transpose(&event.keystroke, cx)
                            || session.handle_active_text_input_navigation(&event.keystroke, cx)
                        {
                            return true;
                        }
                        return session.handle_ai_inline_panel_key(event, window, cx);
                    }
                    if matches!(
                        session.active_ime_target_for_window(window_id, cx),
                        Some(
                            super::ime::WorkspaceImeTarget::KnowledgeSearch
                                | super::ime::WorkspaceImeTarget::KnowledgeRename
                                | super::ime::WorkspaceImeTarget::ReadOnlyText(_)
                        )
                    ) {
                        if session.defer_active_ime_key(&event.keystroke, window, cx) {
                            return false;
                        }
                        if session.handle_active_text_input_edit_shortcut(&event.keystroke, cx)
                            || session
                                .handle_active_text_input_delete_selection(&event.keystroke, cx)
                            || session.handle_active_text_input_newline(&event.keystroke, cx)
                            || session.handle_active_text_input_transpose(&event.keystroke, cx)
                            || session.handle_active_text_input_navigation(&event.keystroke, cx)
                        {
                            return true;
                        }
                        return session.handle_knowledge_input_key(event, window, cx);
                    }
                    if session
                        .knowledge_page(cx)
                        .read(cx)
                        .knowledge_document_dialog_owned_by(window_id)
                    {
                        if session.defer_active_ime_key(&event.keystroke, window, cx) {
                            return false;
                        }
                        if session.handle_active_text_input_edit_shortcut(&event.keystroke, cx)
                            || session
                                .handle_active_text_input_delete_selection(&event.keystroke, cx)
                            || session.handle_active_text_input_newline(&event.keystroke, cx)
                            || session.handle_active_text_input_transpose(&event.keystroke, cx)
                            || session.handle_active_text_input_navigation(&event.keystroke, cx)
                        {
                            return true;
                        }
                        return session.handle_knowledge_document_dialog_key(event, cx);
                    }
                    if matches!(kind, Some(TabKind::Sftp | TabKind::Forwards)) {
                        if session.defer_active_ime_key(&event.keystroke, window, cx) {
                            return false;
                        }
                        if session.handle_active_text_input_edit_shortcut(&event.keystroke, cx)
                            || session
                                .handle_active_text_input_delete_selection(&event.keystroke, cx)
                            || session.handle_active_text_input_transpose(&event.keystroke, cx)
                            || session.handle_active_text_input_navigation(&event.keystroke, cx)
                        {
                            return true;
                        }
                        if kind == Some(TabKind::Sftp) {
                            return session.handle_sftp_key(event, window, cx);
                        }
                        if session.handle_forward_delete_confirm_key(event, cx)
                            || session.handle_forward_edit_modal_key(event, cx)
                        {
                            return true;
                        }
                        return session.handle_forwards_key(event, cx);
                    }
                    if kind == Some(TabKind::Settings)
                        && session
                            .settings_workspace
                            .read(cx)
                            .keybinding_recording_action_id()
                            .is_some()
                        && session
                            .settings_workspace
                            .read(cx)
                            .route_snapshot()
                            .active_tab
                            == SettingsTab::Keybindings
                    {
                        session.handle_keybinding_recording_key(event, cx);
                        return true;
                    }
                    let has_settings_input = session.focused_settings_input.is_some()
                        || session
                            .settings_workspace
                            .read(cx)
                            .settings_entity_focused_input()
                            .is_some()
                        || session
                            .knowledge_page(cx)
                            .read(cx)
                            .focused_settings_input()
                            .is_some();
                    if matches!(
                        kind,
                        Some(TabKind::Settings | TabKind::CloudSync | TabKind::PluginManager)
                    ) {
                        if has_settings_input {
                            if let Some(handled) =
                                handle_detached_ime_text_keys(session, event, window, cx)
                            {
                                return handled;
                            }
                            return session.handle_settings_input_key(event, cx);
                        }
                        if kind == Some(TabKind::Settings)
                            && detached.focus_handle.is_focused(window)
                            && session.open_settings_select.is_none()
                            && session.settings_views.surface.update(cx, |surface, cx| {
                                surface.handle_scroll_key(&event.keystroke, window, cx)
                            })
                        {
                            return true;
                        }
                        if kind == Some(TabKind::CloudSync)
                            && session.handle_cloud_sync_select_key(event, cx)
                        {
                            return true;
                        }
                    }
                    if kind == Some(TabKind::FileManager)
                        && (session.file_manager.read(cx).focused_input.is_some()
                            || session.file_manager.read(cx).dialog.is_some()
                            || (detached.focus_handle.is_focused(window)
                                && oxideterm_gpui_ui::scroll::ScrollKey::from_keystroke(
                                    &event.keystroke,
                                )
                                .is_some()))
                    {
                        if event.keystroke.key != "escape"
                            && session
                                .file_manager
                                .read(cx)
                                .preview_editor()
                                .is_some_and(|editor| editor.read(cx).contains_focus(window, cx))
                        {
                            return false;
                        }
                        if let Some(handled) =
                            handle_detached_ime_text_keys(session, event, window, cx)
                        {
                            return handled;
                        }
                        return session.handle_file_manager_key(event, cx);
                    }
                    if kind == Some(TabKind::Graphics)
                        && session.graphics.read(cx).focused_input().is_some()
                    {
                        if let Some(handled) =
                            handle_detached_ime_text_keys(session, event, window, cx)
                        {
                            return handled;
                        }
                        return session.handle_graphics_key(event, cx);
                    }
                    if kind == Some(TabKind::SessionManager)
                        && session.active_session_manager_input(cx).is_some()
                    {
                        if let Some(handled) =
                            handle_detached_ime_text_keys(session, event, window, cx)
                        {
                            return handled;
                        }
                        return session.handle_session_manager_key(event, cx);
                    }
                    let is_knowledge_window = kind == Some(TabKind::Knowledge);
                    if is_knowledge_window && session.knowledge_leave_confirmation_open(cx) {
                        session.handle_knowledge_leave_confirmation_key(event, window, cx)
                    } else {
                        false
                    }
                });
                if handled {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .on_action(cx.listener(|detached, _: &Quit, _window, cx| {
                detached
                    .session
                    .update(cx, |session, cx| session.request_application_quit(cx));
                cx.stop_propagation();
            }))
            .map(|root| {
                // Window creation can paint this root while its Workspace is leased.
                // Check readiness before reading the shared keyboard-capture owner.
                if !self.ready {
                    return root;
                }
                let workspace = self.session.read(cx);
                if workspace.app_lock.locked {
                    return root;
                }
                let Some(session) = workspace.remote_desktop_session_entity(tab_id, cx) else {
                    return root;
                };
                remote_desktop::remote_desktop_keyboard_capture(
                    root,
                    session,
                    workspace
                        .settings_store
                        .settings()
                        .keybindings
                        .overrides
                        .clone(),
                )
            })
            .child(content)
            .when(
                self.ready
                    && self.session.read(cx).file_manager_bookmarks_resize_active(
                        window.window_handle().window_id(),
                        cx,
                    ),
                |root| {
                    root.child(self.session.update(cx, |workspace, cx| {
                        workspace.render_workspace_pointer_capture_overlay(cx)
                    }))
                },
            )
            .when(
                self.ready
                    && self
                        .session
                        .read(cx)
                        .detached_tab_return_drag
                        .is_some_and(|drag| drag.tab_id == tab_id),
                |root| {
                    root.child(self.session.update(cx, |workspace, cx| {
                        workspace.render_detached_tab_drag_capture(tab_id, cx)
                    }))
                },
            )
    }
}
