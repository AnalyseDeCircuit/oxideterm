use super::*;

pub(in crate::workspace) struct SftpPage {
    view: Entity<SftpWorkspaceEntity>,
    _events: Subscription,
}

/// Pins a synchronous dispatch to its source view without moving or copying page state.
pub(in crate::workspace) struct SftpSurfaceScope {
    slot: Rc<Cell<Option<SftpSurfaceId>>>,
    previous: Option<SftpSurfaceId>,
}

impl Drop for SftpSurfaceScope {
    fn drop(&mut self) {
        self.slot.set(self.previous);
    }
}

impl WorkspaceApp {
    pub(in crate::workspace) fn sftp_views(
        &self,
    ) -> impl Iterator<Item = &Entity<SftpWorkspaceEntity>> {
        std::iter::once(&self.sftp_view).chain(self.sftp_pages.values().map(|p| &p.view))
    }

    pub(in crate::workspace) fn background_transfer_host_label(&self, remote_key: &str) -> String {
        self.browser_routes().transfer_title(
            remote_key,
            |node_id| self.ssh_nodes.get(node_id).map(|node| node.title.clone()),
            &self.i18n,
        )
    }

    pub(in crate::workspace) fn reveal_background_transfer(
        &mut self,
        transfer_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = self.sftp_pages.iter().find_map(|(id, page)| {
            page.view
                .read(cx)
                .transfers
                .iter()
                .any(|transfer| transfer.transfer_id == transfer_id)
                .then_some(*id)
        });
        if let Some(id) = page {
            self.set_active_tab(id, window, cx);
            return;
        }
        let Some(transfer) = self
            .sftp_transfer_manager
            .get_background_transfer(transfer_id)
        else {
            return;
        };
        let title = self.background_transfer_host_label(&transfer.node_id);
        match self.browser_routes().transfer_target(&transfer.node_id) {
            Some(
                SftpRemoteId::Standalone(endpoint)
                | SftpRemoteId::Ftp(endpoint)
                | SftpRemoteId::Container(endpoint),
            ) => self.open_standalone_sftp_tab_surface(endpoint, title, None, cx),
            Some(SftpRemoteId::Node(node_id)) => {
                if self.ssh_nodes.contains_key(&node_id) {
                    if self.embedded_sftp.bound_node() == Some(&node_id) {
                        self.open_sftp_sidebar_surface(node_id, None, cx);
                    } else {
                        self.open_sftp_tab_surface(node_id, None, cx);
                    }
                }
            }
            _ => {}
        }
    }

    pub(in crate::workspace) fn sftp_page_remote_keys(
        &self,
        tab_id: TabId,
        cx: &App,
    ) -> Vec<String> {
        let Some(page) = self.sftp_pages.get(&tab_id) else {
            return Vec::new();
        };
        let view = page.view.read(cx);
        view.current_remote_id
            .iter()
            .chain(view.pair_primary_remote_id.iter())
            .map(SftpRemoteId::storage_key)
            .collect()
    }

    pub(in crate::workspace) fn sftp_surface_id(&self) -> SftpSurfaceId {
        self.sftp_dispatch_surface
            .get()
            .unwrap_or(self.sftp_focused_surface)
    }

    pub(in crate::workspace) fn sftp_input_owns_keys(&self, cx: &App) -> bool {
        self.sftp_view().read(cx).focused_input().is_some()
            && (self.sftp_surface_id() != SftpSurfaceId::Sidebar
                || self.embedded_sftp_sidebar_is_visible(cx))
    }

    pub(in crate::workspace) fn sftp_view(&self) -> &Entity<SftpWorkspaceEntity> {
        match self.sftp_surface_id() {
            SftpSurfaceId::Sidebar => &self.sftp_view,
            SftpSurfaceId::Tab(id) => {
                &self
                    .sftp_pages
                    .get(&id)
                    .expect("SFTP dispatch requires a live page")
                    .view
            }
        }
    }

    pub(in crate::workspace) fn enter_sftp_surface(&self, id: SftpSurfaceId) -> SftpSurfaceScope {
        SftpSurfaceScope {
            slot: self.sftp_dispatch_surface.clone(),
            previous: self.sftp_dispatch_surface.replace(Some(id)),
        }
    }

    pub(in crate::workspace) fn has_sftp_surface(&self, id: SftpSurfaceId) -> bool {
        match id {
            SftpSurfaceId::Sidebar => true,
            SftpSurfaceId::Tab(id) => self.sftp_pages.contains_key(&id),
        }
    }

    pub(in crate::workspace) fn ensure_sftp_page(&mut self, id: TabId, cx: &mut Context<Self>) {
        if self.sftp_pages.contains_key(&id) {
            return;
        }
        let sftp_settings = &self.settings_store.settings().sftp;
        let sort_field = oxideterm_gpui_sftp::sftp_sort_field_from_pref(sftp_settings.sort_field);
        let sort_direction =
            oxideterm_gpui_sftp::sftp_sort_direction_from_pref(sftp_settings.sort_direction);
        let sort_case_sensitive = sftp_settings.sort_case_sensitive;
        let view = cx.new(|cx| {
            let mut entity = SftpWorkspaceEntity::new(cx);
            entity.apply_sort_preferences(sort_field, sort_direction, sort_case_sensitive);
            entity
        });
        let events = cx.subscribe(
            &view,
            move |workspace, _, event: &SftpWorkspaceEvent, cx| {
                workspace.handle_sftp_surface_event(SftpSurfaceId::Tab(id), event, cx);
            },
        );
        self.sftp_pages.insert(
            id,
            SftpPage {
                view,
                _events: events,
            },
        );
    }

    pub(in crate::workspace) fn close_sftp_page(&mut self, id: TabId) {
        if self.sftp_focused_surface == SftpSurfaceId::Tab(id) {
            self.sftp_focused_surface = SftpSurfaceId::Sidebar;
        }
        if self.sftp_dispatch_surface.get() == Some(SftpSurfaceId::Tab(id)) {
            self.sftp_dispatch_surface.set(None);
        }
        self.sftp_pages.remove(&id);
    }

    pub(in crate::workspace) fn focus_sftp_surface(
        &mut self,
        id: SftpSurfaceId,
        cx: &mut Context<Self>,
    ) {
        if self.sftp_focused_surface != id {
            let _scope = self.enter_sftp_surface(self.sftp_focused_surface);
            self.sftp_view().update(cx, |view, cx| {
                view.clear_input_focus(cx);
            });
            self.ime_marked_text = None;
            self.clear_ime_selection();
            self.sftp_focused_surface = id;
            cx.notify();
        }
    }

    pub(in crate::workspace) fn sftp_surface_window(
        &self,
        surface: SftpSurfaceId,
        cx: &App,
    ) -> Option<gpui::WindowId> {
        if !self.has_sftp_surface(surface) {
            return None;
        }
        let detached = match surface {
            SftpSurfaceId::Tab(id) => self.tab_host.read(cx).detached_window_handle(id),
            SftpSurfaceId::Sidebar => None,
        };
        detached
            .or_else(|| {
                self.window_registry
                    .handle_for_role(crate::workspace::window_registry::WindowRole::Main)
            })
            .map(|handle| handle.window_id())
    }

    pub(in crate::workspace) fn handle_sftp_surface_event(
        &mut self,
        surface: SftpSurfaceId,
        event: &SftpWorkspaceEvent,
        cx: &mut Context<Self>,
    ) {
        if !self.has_sftp_surface(surface) {
            return;
        }
        let _scope = self.enter_sftp_surface(surface);
        match event {
            sftp::SftpWorkspaceEvent::InputFocusChanged => {
                if self.sftp_focused_surface == surface {
                    // Focus changes can install or remove the window's platform input handler.
                    cx.notify();
                }
            }
            sftp::SftpWorkspaceEvent::WorkerEffectsReady(effects) => {
                self.handle_sftp_worker_effects(effects, cx);
            }
            sftp::SftpWorkspaceEvent::OpenFileRequested { pane, file } => {
                self.open_or_preview_sftp_file(*pane, file, cx);
            }
            sftp::SftpWorkspaceEvent::OpenSqlitePreviewRequested { pane, file } => {
                self.open_sftp_file_in_sqlite_active_window(*pane, file, cx);
            }
            sftp::SftpWorkspaceEvent::TransferStateRequested { id, state } => {
                self.set_sftp_transfer_state(*id, *state, cx);
            }
            sftp::SftpWorkspaceEvent::CancelOrRemoveTransferRequested { id } => {
                self.cancel_or_remove_sftp_transfer(*id, cx);
            }
            sftp::SftpWorkspaceEvent::ResumeIncompleteTransferRequested { transfer_id } => {
                self.resume_sftp_incomplete_transfer(transfer_id.clone(), cx);
            }
            sftp::SftpWorkspaceEvent::DiscardIncompleteTransferRequested { transfer_id } => {
                self.discard_sftp_incomplete_transfer(transfer_id.clone(), cx);
            }
            sftp::SftpWorkspaceEvent::TooltipRequested { id, label, x, y } => {
                self.queue_workspace_tooltip(id, label, *x, *y, cx);
            }
            sftp::SftpWorkspaceEvent::TooltipCleared { id } => {
                self.clear_workspace_tooltip(id, cx);
            }
            sftp::SftpWorkspaceEvent::PreviewSaveRequested {
                has_bom,
                expected_version,
                path,
                content,
                encoding,
                line_ending,
                generation,
                delivery,
            } => {
                if !self.spawn_remote_sftp_preview_save(
                    expected_version.clone(),
                    path.clone(),
                    content.clone(),
                    encoding.clone(),
                    *line_ending,
                    *has_bom,
                    *generation,
                    delivery.clone(),
                    cx,
                ) {
                    let _ = delivery.send(sftp::SftpWorkerResult::PreviewSaved {
                        generation: *generation,
                        path: path.clone(),
                        content: content.clone(),
                        network_error_message: self.i18n.t("sftp.errors.connection_lost"),
                        result: Err("SFTP connection unavailable".to_string()),
                    });
                }
            }
            sftp::SftpWorkspaceEvent::RemoteLoadReady {
                surface_id,
                remote_id,
                delivery,
            } => {
                self.request_visible_sftp_remote_load(
                    *surface_id,
                    remote_id.clone(),
                    delivery.clone(),
                    cx,
                );
            }
        }
    }
}
