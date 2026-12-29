use super::*;

impl SftpBrowserView {
    pub(super) fn render_sftp_init_error(
        &self,
        error: &SftpViewError,
        _has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let (label, message) = match error {
            SftpViewError::Operation(message) => ("sftp.errors.connection_sync", message),
            SftpViewError::Directory(message) => ("sftp.errors.directory_load_failed", message),
        };
        let elevate_pane = if !cfg!(target_family = "wasm")
            && oxideterm_sftp::error_is_permission_denied(message)
        {
            let sftp = self.sftp_view().read(cx);
            let active_pane = sftp.active_pane;
            let active_supports = match active_pane {
                SftpPane::Local => {
                    sftp.pair_primary_elevation.is_none()
                        && matches!(
                            sftp.pair_primary_remote_id,
                            Some(SftpRemoteId::Node(_) | SftpRemoteId::Standalone(_))
                        )
                }
                SftpPane::Remote => {
                    sftp.remote_elevation.is_none()
                        && matches!(
                            sftp.current_remote_id,
                            Some(SftpRemoteId::Node(_) | SftpRemoteId::Standalone(_))
                        )
                }
            };
            if active_supports {
                Some(active_pane)
            } else if sftp.remote_elevation.is_none()
                && matches!(
                    sftp.current_remote_id,
                    Some(SftpRemoteId::Node(_) | SftpRemoteId::Standalone(_))
                )
            {
                Some(SftpPane::Remote)
            } else {
                None
            }
        } else {
            None
        };
        div()
            .flex()
            .items_center()
            .justify_between()
            .rounded(px(self.tokens.radii.sm))
            .border_1()
            .border_color(rgba((self.tokens.ui.warning << 8) | 0x66))
            .bg(rgba((self.tokens.ui.warning << 8) | 0x1a))
            .px(px(12.0))
            .py(px(8.0))
            .text_size(px(ui.text_xs))
            .text_color(rgb(self.tokens.ui.text))
            .child(self.render_selectable_text_scoped(
                "sftp-init-error",
                (),
                self.i18n.t(label).replace("{{error}}", message),
                self.tokens.ui.text,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .when_some(elevate_pane, |actions, pane| {
                        actions.child(self.render_sftp_text_button(
                            self.i18n.t("sftp.elevation.action_elevate"),
                            true,
                            cx.listener(move |this, _event, window, cx| {
                                window.focus(&this.focus_handle, cx);
                                this.send(SftpBrowserRequest::OpenElevate(pane), Some(window), cx);
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ))
                    })
                    .child(self.render_sftp_text_button(
                        self.i18n.t("sftp.scp.download_path"),
                        false,
                        cx.listener(|this, _event, window, cx| {
                            window.focus(&this.focus_handle, cx);
                            this.send(SftpBrowserRequest::QuickDownload, Some(window), cx);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    ))
                    .child(self.render_sftp_text_button(
                        self.i18n.t("sftp.preview.retry"),
                        false,
                        cx.listener(|this, _event, _window, cx| {
                            this.sftp_view().update(cx, |sftp, cx| {
                                sftp.init_error = None;
                                cx.notify();
                            });
                            if let Some(node_id) = this
                                .sftp_view()
                                .read(cx)
                                .current_remote_id
                                .as_ref()
                                .and_then(SftpRemoteId::node_id)
                                .cloned()
                            {
                                // Retry asks the node owner to rebuild SFTP; SCP remains an
                                // explicit compatibility action beside this control.
                                this.send(SftpBrowserRequest::EnsureConnection(node_id), None, cx);
                            }
                            this.send(SftpBrowserRequest::LoadRemote, None, cx);
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )),
            )
            .into_any_element()
    }

    pub(super) fn render_sftp_elevation_banner(
        &self,
        pane: SftpPane,
        info: &oxideterm_sftp::SftpElevationInfo,
        compact: bool,
        _has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let label = self
            .i18n
            .t("sftp.elevation.banner")
            .replace("{{user}}", &info.target_user);
        let server_path = info.server_path.clone();
        div()
            .h(px(ui.size(24.0)))
            .flex_none()
            .px(px(8.0))
            .bg(rgba((theme.warning << 8) | 0x1a))
            .border_b_1()
            .border_color(rgba((theme.warning << 8) | 0x4d))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(render_lucide_icon(
                        LucideIcon::ShieldAlert,
                        ui.size(SFTP_ICON_SM),
                        rgb(theme.warning),
                    ))
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(ui.text_xs))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.warning))
                            .child(label),
                    )
                    .when(!compact && !server_path.is_empty(), |row| {
                        row.child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .truncate()
                                .font_family(self.mono_font.clone())
                                .text_size(px(ui.text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(server_path),
                        )
                    }),
            )
            .child(
                div()
                    .id(("sftp-elevate-exit", pane as usize))
                    .flex_none()
                    .h(px(ui.size(18.0)))
                    .px(px(6.0))
                    .rounded(px(self.tokens.radii.sm))
                    .border_1()
                    .border_color(rgba((theme.warning << 8) | 0x59))
                    .bg(rgba((theme.warning << 8) | 0x14))
                    .hover(|btn| btn.bg(rgba((theme.warning << 8) | 0x2e)))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .text_size(px(ui.text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(theme.text))
                    .child(self.i18n.t("sftp.elevation.exit"))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, window, cx| {
                            this.send(SftpBrowserRequest::ExitElevate(pane), Some(window), cx);
                            cx.stop_propagation();
                        }),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_sftp_sidebar_permission_recovery(
        &self,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        div()
            .flex_none()
            .px(px(8.0))
            .py(px(6.0))
            .bg(rgba((theme.warning << 8) | 0x1a))
            .border_b_1()
            .border_color(rgba((theme.warning << 8) | 0x4d))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .truncate()
                    .text_size(px(ui.text_xs))
                    .text_color(rgb(theme.text))
                    .child(self.i18n.t("sftp.elevation.permission_denied_hint")),
            )
            .child(
                div()
                    .id("sftp-sidebar-elevate-recovery")
                    .flex_none()
                    .h(px(ui.size(20.0)))
                    .px(px(8.0))
                    .rounded(px(self.tokens.radii.sm))
                    .bg(rgb(theme.accent))
                    .hover(|btn| btn.opacity(0.9))
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .text_size(px(ui.text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(theme.accent_text))
                    .child(self.i18n.t("sftp.elevation.action_elevate"))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, window, cx| {
                            this.send(
                                SftpBrowserRequest::OpenElevate(SftpPane::Remote),
                                Some(window),
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_sftp_external_edit_bar(
        &self,
        compact: bool,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (sessions, expanded) = {
            let sftp = self.sftp_view().read(cx);
            if sftp.external_edit_sessions.is_empty() {
                return None;
            }
            (
                sftp.external_edit_sessions.clone(),
                sftp.external_edit_expanded,
            )
        };
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let has_attention = sessions.iter().any(|s| {
            matches!(
                s.state,
                oxideterm_sftp::SftpExternalEditState::Conflict
                    | oxideterm_sftp::SftpExternalEditState::UploadFailed(_)
                    | oxideterm_sftp::SftpExternalEditState::ElevationLost(_)
            )
        });
        let header_accent = if has_attention {
            theme.warning
        } else {
            theme.accent
        };
        let title = self
            .i18n
            .t("sftp.external_edit.bar_title")
            .replace("{{count}}", &sessions.len().to_string());

        let header = div()
            .id("sftp-external-edit-bar-toggle")
            .h(px(ui.size(24.0)))
            .px(px(8.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(6.0))
            .cursor_pointer()
            .hover(|row| row.bg(sftp_hover_bg(theme.bg_hover, has_background)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.sftp_view().update(cx, |sftp, cx| {
                        sftp.external_edit_expanded = !sftp.external_edit_expanded;
                        cx.notify();
                    });
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(render_lucide_icon(
                        LucideIcon::FileCode,
                        ui.size(SFTP_ICON_SM),
                        rgb(header_accent),
                    ))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(ui.text_xs))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(title),
                    ),
            )
            .child(render_lucide_icon(
                if expanded {
                    LucideIcon::ChevronDown
                } else {
                    LucideIcon::ChevronRight
                },
                ui.size(SFTP_ICON_SM),
                rgb(theme.text_muted),
            ));

        let mut bar = div()
            .flex_none()
            .w_full()
            .rounded(px(if compact { 0.0 } else { self.tokens.radii.sm }))
            .border_1()
            .border_color(if has_attention {
                rgba((theme.warning << 8) | 0x66)
            } else {
                sftp_border(theme.border, has_background)
            })
            .bg(sftp_panel_bg(theme.bg_panel, has_background, 0xff))
            .flex()
            .flex_col()
            .child(header);

        if expanded {
            let mut list = div()
                .w_full()
                .border_t_1()
                .border_color(sftp_border(theme.border, has_background))
                .flex()
                .flex_col();
            for (index, session) in sessions.iter().enumerate() {
                use oxideterm_sftp::SftpExternalEditState;
                let (status_text, status_color) = match &session.state {
                    SftpExternalEditState::Downloading => (
                        self.i18n.t("sftp.external_edit.status_downloading"),
                        theme.text_muted,
                    ),
                    SftpExternalEditState::Watching => (
                        if session.auto_upload {
                            self.i18n.t("sftp.external_edit.status_watching")
                        } else {
                            self.i18n.t("sftp.external_edit.status_paused")
                        },
                        theme.text_muted,
                    ),
                    SftpExternalEditState::Uploading => (
                        self.i18n.t("sftp.external_edit.status_uploading"),
                        theme.accent,
                    ),
                    SftpExternalEditState::Synced => (
                        self.i18n.t("sftp.external_edit.status_synced"),
                        theme.success,
                    ),
                    SftpExternalEditState::Conflict => (
                        self.i18n.t("sftp.external_edit.status_conflict"),
                        theme.warning,
                    ),
                    SftpExternalEditState::UploadFailed(_) => {
                        (self.i18n.t("sftp.external_edit.status_failed"), theme.error)
                    }
                    SftpExternalEditState::ElevationLost(_) => (
                        self.i18n.t("sftp.external_edit.status_elevation_lost"),
                        theme.warning,
                    ),
                    SftpExternalEditState::Stopped => (
                        self.i18n.t("sftp.external_edit.status_paused"),
                        theme.text_muted,
                    ),
                };
                let is_conflict = matches!(session.state, SftpExternalEditState::Conflict);
                let is_elevation_lost =
                    matches!(session.state, SftpExternalEditState::ElevationLost(_));
                let can_sync = !is_elevation_lost
                    && !matches!(
                        session.state,
                        SftpExternalEditState::Downloading | SftpExternalEditState::Uploading
                    );
                let sid_conflict = session.session_id.clone();
                let conflict_name = session.file_name.clone();
                let conflict_remote = session.remote_path.clone();
                let conflict_local = session.local_path.clone();
                let sid_sync = session.session_id.clone();
                let sid_open = session.session_id.clone();
                let sid_stop = session.session_id.clone();

                let mut row = div()
                    .id(("sftp-external-edit-row", index))
                    .h(px(ui.size(26.0)))
                    .px(px(8.0))
                    .when(index > 0, |r| {
                        r.border_t_1()
                            .border_color(rgba((theme.border << 8) | 0x4d))
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.0))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .truncate()
                                    .font_family(self.mono_font.clone())
                                    .text_size(px(ui.text_xs))
                                    .text_color(rgb(theme.text))
                                    .child(session.file_name.clone()),
                            )
                            .when_some(session.elevated_user.clone(), |row, user| {
                                row.child(
                                    div()
                                        .flex_none()
                                        .px(px(4.0))
                                        .rounded(px(self.tokens.radii.sm))
                                        .bg(rgba((theme.warning << 8) | 0x22))
                                        .text_size(px(ui.text_xs))
                                        .text_color(rgb(theme.warning))
                                        .child(format!("sudo·{user}")),
                                )
                            })
                            .child(
                                div()
                                    .flex_none()
                                    .text_size(px(ui.text_xs))
                                    .text_color(rgb(status_color))
                                    .child(status_text),
                            ),
                    );

                let mut actions = div().flex_none().flex().items_center().gap(px(4.0));
                if is_conflict {
                    actions = actions.child(
                        div()
                            .id(("sftp-ext-resolve", index))
                            .h(px(ui.size(18.0)))
                            .px(px(6.0))
                            .rounded(px(self.tokens.radii.sm))
                            .bg(rgba((theme.warning << 8) | 0x24))
                            .border_1()
                            .border_color(rgba((theme.warning << 8) | 0x66))
                            .hover(|b| b.bg(rgba((theme.warning << 8) | 0x38)))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .text_size(px(ui.text_xs))
                            .text_color(rgb(theme.text))
                            .child(self.i18n.t("sftp.external_edit.action_resolve"))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _event, _window, cx| {
                                    this.sftp_view().update(cx, |sftp, cx| {
                                        sftp.set_dialog(SftpDialog::ExternalEditConflict {
                                            session_id: sid_conflict.clone(),
                                            file_name: conflict_name.clone(),
                                            remote_path: conflict_remote.clone(),
                                            local_path: conflict_local.clone(),
                                        });
                                        cx.notify();
                                    });
                                    cx.stop_propagation();
                                }),
                            ),
                    );
                } else if can_sync {
                    actions = actions.child(self.workspace_tooltip_icon_button(
                        LucideIcon::Upload,
                        ui.size(SFTP_ICON_SM),
                        rgb(if session.has_unsynced_changes {
                            theme.accent
                        } else {
                            theme.text_muted
                        }),
                        IconButtonOptions::compact(ui.size(20.0)),
                        self.i18n.t("sftp.external_edit.action_sync_now"),
                        "sftp-ext-sync",
                        true,
                        cx.listener(move |this, _event, _window, cx| {
                            this.send(
                                SftpBrowserRequest::ExternalEditSyncNow(sid_sync.clone(), false),
                                None,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                        cx.entity(),
                    ));
                }
                actions = actions
                    .child(self.workspace_tooltip_icon_button(
                        LucideIcon::ExternalLink,
                        ui.size(SFTP_ICON_SM),
                        rgb(theme.text_muted),
                        IconButtonOptions::compact(ui.size(20.0)),
                        self.i18n.t("sftp.external_edit.action_open_local"),
                        "sftp-ext-open",
                        true,
                        cx.listener(move |this, _event, _window, cx| {
                            this.send(
                                SftpBrowserRequest::ExternalEditOpenLocal(sid_open.clone()),
                                None,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                        cx.entity(),
                    ))
                    .child(self.workspace_tooltip_icon_button(
                        LucideIcon::X,
                        ui.size(SFTP_ICON_SM),
                        rgb(theme.text_muted),
                        IconButtonOptions::compact(ui.size(20.0)),
                        self.i18n.t("sftp.external_edit.action_stop"),
                        "sftp-ext-stop",
                        true,
                        cx.listener(move |this, _event, _window, cx| {
                            this.send(
                                SftpBrowserRequest::ExternalEditStop(sid_stop.clone()),
                                None,
                                cx,
                            );
                            cx.stop_propagation();
                        }),
                        cx.entity(),
                    ));
                row = row.child(actions);
                list = list.child(row);
            }
            bar = bar.child(list);
        }

        Some(bar.into_any_element())
    }

    pub(super) fn render_sftp_icon_button(
        &self,
        icon: LucideIcon,
        title: String,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        workspace: gpui::Entity<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        self.workspace_tooltip_icon_button(
            icon,
            ui.size(SFTP_ICON_SM),
            rgb(self.tokens.ui.text),
            IconButtonOptions::opaque_toolbar(ui.size(SFTP_TOOL_BUTTON), ButtonRadius::Md),
            title,
            "sftp-icon-button",
            true,
            listener,
            workspace,
        )
    }

    pub(super) fn render_sftp_nav_button(
        &self,
        pane: SftpPane,
        target: &'static str,
        icon: LucideIcon,
        label_key: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_sftp_icon_button(
            icon,
            self.i18n.t(label_key),
            cx.listener(move |this, _event, _window, cx| {
                this.navigate_path(pane, target, cx);
                cx.stop_propagation();
                cx.notify();
            }),
            cx.entity(),
        )
    }

    pub(super) fn render_sftp_more_actions_button(
        &self,
        kind: SftpActionMenuKind,
        active_indicator: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let open = self.sftp_view().read(cx).action_menu.is_some_and(|menu| {
            menu.kind == kind && !matches!(menu.page, SftpActionMenuPage::Sort { from_main: false })
        });
        let prefix = match kind {
            SftpActionMenuKind::Sidebar => "sftp-sidebar-more-actions",
            SftpActionMenuKind::Local => "sftp-local-more-actions",
            SftpActionMenuKind::Remote => "sftp-remote-more-actions",
        };
        let button = self.workspace_tooltip_icon_button(
            LucideIcon::MoreVertical,
            ui.size(SFTP_ICON_SM),
            rgb(if open { theme.accent } else { theme.text }),
            IconButtonOptions {
                background: open.then(|| rgb(theme.shell_active_bg())),
                ..IconButtonOptions::opaque_toolbar(ui.size(SFTP_TOOL_BUTTON), ButtonRadius::Md)
            },
            self.i18n.t("sftp.toolbar.more_actions"),
            prefix,
            true,
            cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                let already_open = this.sftp_view().read(cx).action_menu.is_some_and(|menu| {
                    menu.kind == kind
                        && !matches!(menu.page, SftpActionMenuPage::Sort { from_main: false })
                });
                let next = (!already_open).then(|| SftpActionMenu {
                    kind,
                    page: SftpActionMenuPage::Main,
                    x: f32::from(event.position.x),
                    y: f32::from(event.position.y),
                });
                this.sftp_view().update(cx, |sftp, cx| {
                    sftp.dismiss_context_menu(cx);
                    sftp.action_menu = next;
                    cx.notify();
                });
                cx.stop_propagation();
            }),
            cx.entity(),
        );
        if !active_indicator {
            return button;
        }
        div()
            .relative()
            .flex_none()
            .child(button)
            .child(
                div()
                    .absolute()
                    .top(px(3.0))
                    .right(px(3.0))
                    .size(px(5.0))
                    .rounded_full()
                    .bg(rgb(theme.accent)),
            )
            .into_any_element()
    }

    pub(super) fn render_sftp_sidebar_sort_button(
        &self,
        field: SftpSortField,
        direction: SftpSortDirection,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let open = self.sftp_view().read(cx).action_menu.is_some_and(|menu| {
            menu.kind == SftpActionMenuKind::Sidebar
                && matches!(menu.page, SftpActionMenuPage::Sort { from_main: false })
        });
        let custom_sort = field != SftpSortField::Name
            || direction != SftpSortDirection::Asc
            || self.sort_case_sensitive;
        let icon = match (field, direction) {
            (SftpSortField::Name, SftpSortDirection::Asc) => LucideIcon::ArrowUpAZ,
            (SftpSortField::Name, SftpSortDirection::Desc) => LucideIcon::ArrowDownAZ,
            _ => LucideIcon::ArrowUpDown,
        };
        let field_label = match field {
            SftpSortField::Name => self.i18n.t("sftp.sort.by_name"),
            SftpSortField::Size => self.i18n.t("sftp.sort.by_size"),
            SftpSortField::Modified => self.i18n.t("sftp.sort.by_modified"),
        };
        let direction_label = match direction {
            SftpSortDirection::Asc => self.i18n.t("sftp.sort.ascending"),
            SftpSortDirection::Desc => self.i18n.t("sftp.sort.descending"),
        };
        let tooltip = if self.sort_case_sensitive {
            format!(
                "{} · {} ({}, {})",
                self.i18n.t("sftp.sort.title"),
                field_label,
                direction_label,
                self.i18n.t("sftp.sort.case_sensitive"),
            )
        } else {
            format!(
                "{} · {} ({})",
                self.i18n.t("sftp.sort.title"),
                field_label,
                direction_label,
            )
        };
        self.workspace_tooltip_icon_button(
            icon,
            ui.size(SFTP_ICON_SM),
            rgb(if open || custom_sort {
                theme.accent
            } else {
                theme.text_muted
            }),
            IconButtonOptions {
                background: open.then(|| rgb(theme.shell_active_bg())),
                ..IconButtonOptions::opaque_toolbar(ui.size(20.0), ButtonRadius::Sm)
            },
            tooltip,
            "sftp-sidebar-sort",
            true,
            cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                let already_open = this.sftp_view().read(cx).action_menu.is_some_and(|menu| {
                    menu.kind == SftpActionMenuKind::Sidebar
                        && matches!(menu.page, SftpActionMenuPage::Sort { from_main: false })
                });
                let next = (!already_open).then(|| SftpActionMenu {
                    kind: SftpActionMenuKind::Sidebar,
                    page: SftpActionMenuPage::Sort { from_main: false },
                    x: f32::from(event.position.x),
                    y: f32::from(event.position.y),
                });
                this.sftp_view().update(cx, |sftp, cx| {
                    sftp.dismiss_context_menu(cx);
                    sftp.action_menu = next;
                    cx.notify();
                });
                cx.stop_propagation();
            }),
            cx.entity(),
        )
    }

    pub(super) fn render_sftp_sync_browsing_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let active = self.sftp_view().read(cx).sync_browsing;
        let mut title = self.i18n.t(if active {
            "sftp.toolbar.sync_browsing_on"
        } else {
            "sftp.toolbar.sync_browsing_off"
        });
        title.push('\n');
        title.push_str(&self.i18n.t("sftp.toolbar.sync_browsing_hint"));
        self.workspace_tooltip_icon_button(
            LucideIcon::Link2,
            ui.size(SFTP_ICON_SM),
            rgb(if active { theme.accent } else { theme.text }),
            IconButtonOptions {
                background: active.then(|| rgb(theme.shell_active_bg())),
                ..IconButtonOptions::opaque_toolbar(ui.size(SFTP_TOOL_BUTTON), ButtonRadius::Md)
            },
            title,
            "sftp-sync-browsing",
            true,
            cx.listener(|this, _, _, cx| {
                this.sftp_view().update(cx, |sftp, cx| {
                    sftp.sync_browsing = !sftp.sync_browsing;
                    cx.notify();
                });
                cx.stop_propagation();
            }),
            cx.entity(),
        )
    }

    pub(super) fn render_sftp_bookmarks_button(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        // A remote-to-remote pair has no local pane; the saved pair would be
        // ambiguous, so the entry point is disabled with an explanatory tooltip.
        let pair_mode = self.sftp_pair_primary_remote_id(cx).is_some();
        let has_remote = self.sftp_view().read(cx).current_remote_id.is_some();
        let title = if pair_mode {
            self.i18n.t("sftp.bookmarks.unavailable_pair")
        } else {
            self.i18n.t("sftp.bookmarks.title")
        };
        self.workspace_tooltip_icon_button(
            LucideIcon::Star,
            ui.size(SFTP_ICON_SM),
            rgb(self.tokens.ui.text),
            IconButtonOptions {
                disabled: pair_mode || !has_remote,
                ..IconButtonOptions::opaque_toolbar(ui.size(SFTP_TOOL_BUTTON), ButtonRadius::Md)
            },
            title,
            "sftp-bookmarks",
            true,
            cx.listener(|this, event: &MouseDownEvent, _window, cx| {
                this.bookmarks
                    .update(cx, |bookmarks, cx| bookmarks.load(cx));
                let open = this.sftp_view().read(cx).bookmark_menu.is_some();
                let next = (!open).then(|| SftpBookmarkMenu {
                    x: f32::from(event.position.x),
                    y: f32::from(event.position.y),
                });
                this.sftp_view().update(cx, |sftp, cx| {
                    sftp.dismiss_context_menu(cx);
                    sftp.bookmark_menu = next;
                    cx.notify();
                });
                cx.stop_propagation();
            }),
            cx.entity(),
        )
    }

    pub(super) fn render_sftp_refresh_button(
        &self,
        pane: SftpPane,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_sftp_icon_button(
            LucideIcon::RefreshCw,
            self.i18n.t("sftp.toolbar.refresh"),
            cx.listener(move |this, _event, _window, cx| {
                match pane {
                    SftpPane::Local => {
                        if this.sftp_pair_primary_remote_id(cx).is_some() {
                            this.send(SftpBrowserRequest::LoadPairPrimary, None, cx);
                            cx.stop_propagation();
                            cx.notify();
                            return;
                        }
                        // Local refresh only re-reads the visible directory and
                        // must not disturb the node-owned remote SFTP session.
                        this.sftp_view().update(cx, |sftp, cx| {
                            sftp.reload_local_directory(Some(BrowseAudit::capture()), cx);
                        });
                    }
                    SftpPane::Remote => {
                        this.sftp_view().update(cx, |sftp, cx| {
                            sftp.clear_sftp_tree_state();
                            cx.notify();
                        });
                        this.send(SftpBrowserRequest::LoadRemote, None, cx);
                    }
                }
                cx.stop_propagation();
                cx.notify();
            }),
            cx.entity(),
        )
    }

    pub(super) fn render_sftp_transfer_button(
        &self,
        pane: SftpPane,
        direction: SftpTransferDirection,
        icon: LucideIcon,
        label: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let mut options = ToolbarButtonOptions::compact_text(
            ButtonVariant::Ghost,
            ButtonRadius::Sm,
            ui.size(24.0),
            8.0,
            ui.text_xs,
        );
        options.button.disabled = self.sftp_view().read(cx).transfer_blocked();
        self.workspace_toolbar_action_button(
            label,
            Some(render_lucide_icon(
                icon,
                ui.size(SFTP_ICON_SM),
                rgb(theme.text),
            )),
            ToolbarButtonOptions {
                icon_gap: Some(4.0),
                text_color: Some(rgb(theme.text)),
                hover_background: Some(rgb(theme.bg_hover)),
                ..options
            },
            cx.listener(move |this, _event, _window, cx| {
                this.send(SftpBrowserRequest::Transfer(pane, direction), None, cx);
                cx.stop_propagation();
                cx.notify();
            }),
        )
        .into_any_element()
    }

    pub(super) fn render_sftp_text_button(
        &self,
        label: String,
        primary: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let variant = if primary {
            SftpButtonVariant::Default
        } else {
            SftpButtonVariant::Secondary
        };
        self.render_sftp_button_variant(label, variant, listener)
    }

    pub(super) fn render_sftp_button_variant(
        &self,
        label: String,
        variant: SftpButtonVariant,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        crate::style::render_sftp_button_variant(&self.tokens, label, variant, listener)
    }
}
