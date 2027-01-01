use super::*;

impl WorkspaceApp {
    pub(in crate::workspace) fn render_sftp_presentation_dialog(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.sftp_presentation_request.as_ref()?;
        let window = cx.weak_entity();
        Some(oxideterm_gpui_sftp::render_presentation_choice(
            &self.tokens,
            &self.i18n,
            Rc::new(move |preference, cx| {
                let _ = window.update(cx, |app, cx| {
                    if let Some(preference) = preference {
                        app.choose_sftp_presentation(preference, cx);
                    } else {
                        app.sftp_presentation_request = None;
                        cx.notify();
                    }
                });
            }),
        ))
    }

    pub(in crate::workspace) fn render_sftp_sidebar_surface(
        &self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let _scope = self.enter_sftp_surface(SftpSurfaceId::Sidebar);
        let target = self.embedded_sftp_target(cx);
        let title = target
            .as_ref()
            .and_then(|node_id| self.ssh_nodes.get(node_id).map(|node| (node_id, node)))
            .map(|(node_id, node)| {
                if self.privacy_mode {
                    let host = self
                        .node_router
                        .node_metadata(node_id)
                        .map(|meta| meta.host);
                    oxideterm_gpui_ui::mask_display_name(&node.title, host.as_deref())
                } else {
                    node.title.clone()
                }
            })
            .unwrap_or_else(|| self.i18n.t("sftp.sidebar.remote_host"));
        self.mount_sftp_browser(true, target, title, None, false, cx)
    }

    pub(in crate::workspace) fn render_sftp_surface(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab_id) = self.active_tab_id(cx) else {
            let has_background = self.background_surface_active("sftp");
            return self.render_empty_workspace(
                f32::from(window.viewport_size().width),
                has_background,
                cx,
            );
        };
        self.render_sftp_surface_for_tab(tab_id, window, cx)
    }

    pub(in crate::workspace) fn render_sftp_surface_for_tab(
        &self,
        tab_id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let _scope = self.enter_sftp_surface(SftpSurfaceId::Tab(tab_id));
        let Some(remote_id) = self.sftp_remote_id_for_tab(tab_id) else {
            let has_background = self.background_surface_active("sftp");
            return self.render_empty_workspace(
                f32::from(window.viewport_size().width),
                has_background,
                cx,
            );
        };
        let view = self.sftp_view().read(cx);
        if view.remote_load_pending && !view.remote_load_inflight {
            self.request_visible_sftp_remote_load(
                SftpSurfaceId::Tab(tab_id),
                remote_id.clone(),
                view.worker_sender(),
                cx,
            );
        }
        let (remote_title, pair_primary_title) = self.browser_routes().browser_titles(
            &remote_id,
            self.sftp_pair_primary_remote_id(cx),
            &self.connection_store,
            self.privacy_mode,
            |id| self.ssh_nodes.get(id).map(|node| node.title.clone()),
        );

        self.mount_sftp_browser(
            false,
            None,
            remote_title,
            pair_primary_title,
            self.background_surface_active("sftp"),
            cx,
        )
    }

    fn mount_sftp_browser(
        &self,
        sidebar: bool,
        target: Option<NodeId>,
        remote_title: String,
        pair_primary_title: Option<String>,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use super::super::selectable_text::selectable_document_group_id;
        use oxideterm_gpui_sftp::{SelectionRole, SftpBrowserFrame, SftpBrowserView};
        let source = self.sftp_view().clone();
        let surface = self.sftp_surface_id();
        let window_owner = cx.entity().downgrade();
        let text = self.selectable_text_render_state(cx);
        let anchors = self.text_input_anchors.clone();
        let reveal_terminal_key =
            crate::keybindings::action_definition("sftp.revealTerminalDirectory")
                .and_then(|definition| {
                    crate::keybindings::effective_combo(
                        definition,
                        &self.settings_store.settings().keybindings.overrides,
                        crate::keybindings::KeybindingSide::current(),
                    )
                })
                .map(|combo| crate::keybindings::format_combo(&combo));
        let bookmark_remote_key = source
            .read(cx)
            .current_remote_id
            .as_ref()
            .map(|remote| self.sftp_bookmark_key_for_remote(remote));
        let frame = SftpBrowserFrame {
            sidebar,
            scrollbar_right_inset: if sidebar
                && !self.settings_store.settings().sidebar_ui.swap_sidebars
            {
                oxideterm_gpui_ui::separator::SIDEBAR_RESIZE_HOTZONE_WIDTH
            } else {
                0.0
            },
            sidebar_target: target,
            sidebar_open: self.embedded_sftp.bound_node().cloned(),
            active_sftp_tab: self
                .active_tab(cx)
                .is_some_and(|tab| tab.kind == TabKind::Sftp),
            embedded_sftp_pinned: self.embedded_sftp.is_pinned(),
            remote_title,
            pair_primary_title,
            terminal_directory: self.sftp_terminal_directory(cx),
            follow_terminal_directory: self
                .settings_store
                .settings()
                .sftp
                .follow_terminal_directory,
            reveal_terminal_key,
            can_sync_terminal: self.sftp_terminal_target_pane(cx).is_some(),
            sftp_console_enabled: self.settings_store.settings().sftp.console_enabled,
            external_editors: self.settings_store.settings().sftp.external_editors.clone(),
            has_background,
            tree_enabled: self.settings_store.settings().sftp.sidebar_view_mode
                == oxideterm_settings::SftpSidebarViewMode::Tree,
            sidebar_sort_field: oxideterm_gpui_sftp::sftp_sort_field_from_pref(
                self.settings_store.settings().sftp.sort_field,
            ),
            sidebar_sort_direction: oxideterm_gpui_sftp::sftp_sort_direction_from_pref(
                self.settings_store.settings().sftp.sort_direction,
            ),
            sort_case_sensitive: self.settings_store.settings().sftp.sort_case_sensitive,
            bookmarks: self.sftp_bookmarks.clone(),
            bookmark_remote_key,
            tokens: self.tokens,
            i18n: self.i18n.clone(),
            focus_handle: self.focus_handle.clone(),
            mono_font: settings_mono_font_family(self.settings_store.settings()),
            ime: [
                SftpInput::LocalPath,
                SftpInput::RemotePath,
                SftpInput::LocalFilter,
                SftpInput::RemoteFilter,
            ]
            .into_iter()
            .map(|input| (input, self.sftp_input_ime(surface, input, cx)))
            .collect(),
            completion_anchor: Rc::new(move |input| {
                anchors.bounds(WorkspaceImeTarget::Sftp(surface, input).anchor_id())
            }),
            selectable: Rc::new(move |role, group, id, order, value, color| {
                let role = match role {
                    SelectionRole::Document => SelectableTextRole::PlainDocument,
                    SelectionRole::RowSafe => SelectableTextRole::RowSafe,
                    SelectionRole::NonSelectable => SelectableTextRole::NonSelectable,
                };
                text.render_display_text_with_id_in_group(
                    role,
                    group.unwrap_or_else(selectable_document_group_id),
                    id,
                    order,
                    value,
                    color,
                )
            }),
            dispatch: Rc::new(move |request, window, cx| {
                let _ = window_owner.update(cx, |app, cx| {
                    if !app.has_sftp_surface(surface) {
                        return;
                    }
                    let _scope = app.enter_sftp_surface(surface);
                    app.handle_sftp_browser_request(surface, request, window, cx);
                });
            }),
        };
        SftpBrowserView::mount(&source, frame, cx)
    }

    fn handle_sftp_browser_request(
        &mut self,
        surface: SftpSurfaceId,
        request: SftpBrowserRequest,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        match request {
            SftpBrowserRequest::Focus => self.focus_sftp_surface(surface, cx),
            SftpBrowserRequest::CloseSidebar(node) => {
                if self.embedded_sftp.bound_node() == node.as_ref() {
                    self.close_embedded_sftp(cx);
                }
            }
            SftpBrowserRequest::OpenTab(node, path) => {
                self.open_sftp_tab_surface(node, Some(path), cx)
            }
            SftpBrowserRequest::TogglePin => {
                self.embedded_sftp.toggle_pin();
                self.activate_embedded_sftp_sidebar_if_visible(cx);
                cx.notify();
            }
            SftpBrowserRequest::BrowseUploads => self.browse_sftp_upload_files(cx),
            SftpBrowserRequest::BrowseFolder => self.browse_sftp_local_folder(cx),
            SftpBrowserRequest::ResizeCaptureChanged => cx.notify(),
            SftpBrowserRequest::RevealTerminalDirectory => self.reveal_sftp_terminal_directory(cx),
            SftpBrowserRequest::ToggleFollowTerminalDirectory => self.edit_settings(
                |settings| {
                    settings.sftp.follow_terminal_directory =
                        !settings.sftp.follow_terminal_directory;
                },
                cx,
            ),
            SftpBrowserRequest::SyncTerminalDirectory(path) => {
                if let Some(window) = window {
                    self.sync_sftp_directory_to_terminal(path, window, cx);
                }
            }
            SftpBrowserRequest::OpenSftpConsole(remote_path) => {
                if let Some(window) = window {
                    self.open_sftp_console_for_active_sftp_surface(remote_path, window, cx);
                }
            }
            SftpBrowserRequest::OpenElevate(pane) => {
                self.open_sftp_elevate_dialog(pane, cx);
            }
            SftpBrowserRequest::ExitElevate(pane) => {
                self.exit_sftp_elevation(pane, cx);
            }
            SftpBrowserRequest::ToggleTreeMode => self.edit_settings(
                |settings| {
                    use oxideterm_settings::SftpSidebarViewMode::{Flat, Tree};
                    settings.sftp.sidebar_view_mode = match settings.sftp.sidebar_view_mode {
                        Flat => Tree,
                        Tree => Flat,
                    };
                },
                cx,
            ),
            SftpBrowserRequest::SetSortPreferences { field, direction } => self.edit_settings(
                |settings| {
                    settings.sftp.sort_field = oxideterm_gpui_sftp::sftp_sort_field_to_pref(field);
                    settings.sftp.sort_direction =
                        oxideterm_gpui_sftp::sftp_sort_direction_to_pref(direction);
                },
                cx,
            ),
            SftpBrowserRequest::ToggleSortCaseSensitive => self.edit_settings(
                |settings| {
                    settings.sftp.sort_case_sensitive = !settings.sftp.sort_case_sensitive;
                },
                cx,
            ),
            SftpBrowserRequest::EnsureConnection(node) => {
                self.ensure_node_connection_started(&node, cx);
            }
            SftpBrowserRequest::QuickDownload => self.queue_quick_scp_download(cx),
            SftpBrowserRequest::LoadPairPrimary => self.request_sftp_pair_primary_load(cx),
            SftpBrowserRequest::LoadRemote => self.request_sftp_remote_load(cx),
            SftpBrowserRequest::Transfer(pane, direction) => {
                self.queue_sftp_transfers(pane, direction, cx)
            }
            SftpBrowserRequest::TreeDownload(file) => self.queue_sftp_tree_download(file, cx),
            SftpBrowserRequest::Preview(pane, file) => {
                self.open_or_preview_sftp_file(pane, &file, cx)
            }
            SftpBrowserRequest::OpenInSqlite(pane, file) => {
                if let Some(window) = window {
                    self.open_sftp_file_in_sqlite(pane, &file, window, cx);
                }
            }
            SftpBrowserRequest::EditFile(pane, file) => {
                self.open_sftp_file_with_default_editor(pane, &file, cx)
            }
            SftpBrowserRequest::EditFileBuiltIn(pane, file) => {
                self.open_sftp_file_for_direct_edit(pane, &file, cx)
            }
            SftpBrowserRequest::EditFileExternal(pane, file, target) => {
                self.open_sftp_file_in_external_editor(pane, &file, target, cx)
            }
            SftpBrowserRequest::ExternalEditSyncNow(session_id, force_overwrite) => {
                self.sftp_external_edits
                    .sync_now(&session_id, force_overwrite);
            }
            SftpBrowserRequest::ExternalEditReloadRemote(session_id) => {
                self.sftp_external_edits.reload_remote(&session_id);
            }
            SftpBrowserRequest::ExternalEditStop(session_id) => {
                self.sftp_external_edits.stop_session(&session_id);
            }
            SftpBrowserRequest::ExternalEditOpenLocal(session_id) => {
                if let Err(err) = self.sftp_external_edits.open_local_copy(&session_id) {
                    self.push_sftp_toast(
                        self.i18n.t("sftp.toast.open_external_failed"),
                        Some(err),
                        TerminalNoticeVariant::Error,
                        cx,
                    );
                }
            }
            SftpBrowserRequest::ExternalEditToggleAutoUpload(session_id, enabled) => {
                self.sftp_external_edits
                    .set_auto_upload(&session_id, enabled);
            }
            SftpBrowserRequest::Extract(file) => self.extract_remote_sftp_archive(file, cx),
            SftpBrowserRequest::SaveBookmark => self.save_current_sftp_bookmark(cx),
            SftpBrowserRequest::ToggleBookmarkSyncBrowsing(id) => {
                let result = self
                    .sftp_bookmarks
                    .update(cx, |bookmarks, cx| bookmarks.toggle_sync_browsing(&id, cx));
                self.sftp_bookmark_write_result(result, cx);
            }
            SftpBrowserRequest::RemoveBookmark(id) => {
                let result = self
                    .sftp_bookmarks
                    .update(cx, |bookmarks, cx| bookmarks.remove(&id, cx));
                self.sftp_bookmark_write_result(result, cx);
            }
            SftpBrowserRequest::DismissOutside => {
                if let Some(window) = window {
                    self.dismiss_transient_workspace_overlays_from_outside_pointer(window, cx);
                }
            }
            SftpBrowserRequest::InputPressed(input, event) => {
                if let Some(window) = window {
                    self.ime_marked_text = None;
                    window.focus(&self.focus_handle, cx);
                    self.begin_ime_selection_from_mouse_down(
                        WorkspaceImeTarget::Sftp(surface, input),
                        &event,
                        window,
                        cx,
                    );
                }
            }
            SftpBrowserRequest::InputDragged(event) => {
                if let Some(window) = window {
                    self.update_ime_selection_drag_from_mouse_move(&event, window, cx);
                }
            }
            SftpBrowserRequest::TransferFiles(pane, direction, names) => {
                self.queue_sftp_named_transfers(pane, direction, names, cx);
            }
            SftpBrowserRequest::ExternalDrop(paths) => {
                self.queue_sftp_external_upload_paths(&paths, cx)
            }
        }
    }

    fn save_current_sftp_bookmark(&self, cx: &mut Context<Self>) {
        let view = self.sftp_view().read(cx);
        let Some(remote) = view.current_remote_id.as_ref() else {
            return;
        };
        let (local_path, remote_path) = (
            view.local_path.trim().to_owned(),
            view.remote_path.trim().to_owned(),
        );
        let remote_key = self.sftp_bookmark_key_for_remote(remote);
        let sync_browsing = view.sync_browsing;
        if let Some(existing) = self.sftp_bookmarks.update(cx, |bookmarks, cx| {
            bookmarks.find_duplicate(&remote_key, &local_path, &remote_path, cx)
        }) {
            self.sftp_view().update(cx, |sftp, cx| {
                sftp.open_bookmark_edit_dialog(&existing, true, false, cx);
            });
            return;
        }
        let template = self.i18n.t("sftp.bookmarks.default_name");
        match self.sftp_bookmarks.update(cx, |bookmarks, cx| {
            bookmarks.save_paths(
                remote_key,
                local_path,
                remote_path,
                sync_browsing,
                &template,
                cx,
            )
        }) {
            Ok(true) => self.push_sftp_toast(
                self.i18n.t("sftp.bookmarks.saved"),
                None,
                TerminalNoticeVariant::Success,
                cx,
            ),
            Ok(false) => {}
            Err(error) => {
                self.sftp_bookmark_write_result(Err(error), cx);
            }
        }
    }

    fn open_sftp_elevate_dialog(&mut self, pane: SftpPane, cx: &mut Context<Self>) {
        let remote_id = {
            let sftp = self.sftp_view().read(cx);
            match pane {
                SftpPane::Local => sftp.pair_primary_remote_id.clone(),
                SftpPane::Remote => sftp.current_remote_id.clone(),
            }
        };
        let Some(remote_id) = remote_id else {
            return;
        };
        if !matches!(
            remote_id,
            SftpRemoteId::Node(_) | SftpRemoteId::Standalone(_)
        ) {
            return;
        }
        let host_title = self
            .browser_routes()
            .browser_titles(
                &remote_id,
                None,
                &self.connection_store,
                self.privacy_mode,
                |id| self.ssh_nodes.get(id).map(|node| node.title.clone()),
            )
            .0;
        let saved_credentials = self.saved_sudo_credentials_for_remote(&remote_id);
        self.sftp_view().update(cx, |sftp, cx| {
            sftp.open_elevate_dialog(pane, remote_id, host_title, saved_credentials, cx);
        });
    }

    pub(in crate::workspace) fn saved_sudo_credentials_for_remote(
        &self,
        remote_id: &SftpRemoteId,
    ) -> Vec<SftpElevationCredentialChoice> {
        let SftpRemoteId::Node(node_id) = remote_id else {
            return Vec::new();
        };
        // Match terminal privilege helper boundary: never auto-offer saved secrets for discovery nodes.
        if self
            .node_router
            .runtime_store()
            .discovery_origin(node_id)
            .is_some()
        {
            return Vec::new();
        }
        let host = self
            .node_router
            .node_metadata(node_id)
            .map(|snapshot| snapshot.host)
            .unwrap_or_default();
        let is_sudo_password = |cred: &oxideterm_connections::SavedPrivilegeCredential| {
            cred.enabled
                && cred.prompt_type == oxideterm_connections::PrivilegePromptType::Sudo
                && cred.response_mode == oxideterm_connections::PrivilegeResponseMode::PasswordOnly
                && cred.keychain_id.is_some()
        };
        let mut choices = Vec::new();
        if let Some(scope_id) = self
            .ssh_privilege_scope_id_for_node(node_id)
            .filter(|id| self.connection_store.get(id).is_some())
            && let Ok(credentials) = self.connection_store.list_privilege_credentials(&scope_id)
        {
            for cred in credentials.into_iter().filter(is_sudo_password) {
                choices.push(SftpElevationCredentialChoice {
                    scope_id: scope_id.clone(),
                    credential_id: cred.id,
                    label: cred.label,
                    username_hint: cred.username_hint,
                });
            }
        }
        if let Ok(common) = self
            .connection_store
            .list_privilege_credentials(oxideterm_connections::SSH_COMMON_PRIVILEGE_SCOPE_ID)
        {
            for cred in common.into_iter().filter(is_sudo_password) {
                let host_matches = cred.host_patterns.is_empty()
                    || (!host.is_empty()
                        && cred.host_patterns.iter().any(|pattern| {
                            oxideterm_connections::privilege_host_pattern_matches(&host, pattern)
                        }));
                if host_matches {
                    choices.push(SftpElevationCredentialChoice {
                        scope_id: oxideterm_connections::SSH_COMMON_PRIVILEGE_SCOPE_ID.to_owned(),
                        credential_id: cred.id,
                        label: cred.label,
                        username_hint: cred.username_hint,
                    });
                }
            }
        }
        choices
    }

    fn exit_sftp_elevation(&mut self, pane: SftpPane, cx: &mut Context<Self>) {
        let removed = self
            .sftp_view()
            .update(cx, |sftp, cx| sftp.clear_elevation(pane, cx));
        if let Some(info) = removed {
            match pane {
                SftpPane::Local => self.request_sftp_pair_primary_load(cx),
                SftpPane::Remote => self.request_sftp_remote_load(cx),
            }
            self.push_sftp_toast(
                self.i18n
                    .t("sftp.elevation.toast_disabled")
                    .replace("{{user}}", &info.target_user),
                None,
                TerminalNoticeVariant::Default,
                cx,
            );
        }
    }
}
