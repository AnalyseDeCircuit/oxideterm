use super::*;
use oxideterm_gpui_ui::context_menu::{context_menu_content, context_menu_separator};
use oxideterm_gpui_ui::scroll::ScrollableElement;

impl SftpBrowserView {
    pub(super) fn render_sftp_context_menu(
        &self,
        menu: SftpContextMenu,
        window: &Window,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let viewport = window.viewport_size();
        let menu_width = oxideterm_gpui_ui::estimate_menu_width(
            &self.tokens,
            ui.size(SFTP_CONTEXT_MENU_WIDTH),
            ui.size(300.0),
            true,
            [
                self.i18n.t("sftp.context.upload"),
                self.i18n.t("sftp.context.download"),
                self.i18n.t("sftp.context.preview"),
                self.i18n.t("sftp.context.edit"),
                self.i18n.t("sftp.context.open_with"),
                self.i18n.t("sftp.context.extract"),
                self.i18n.t("sftp.context.rename"),
                self.i18n.t("sftp.context.permissions"),
                self.i18n.t("sftp.context.copy_path"),
                self.i18n.t("sftp.context.delete"),
                self.i18n.t("sftp.context.new_folder"),
                self.i18n.t("settings_view.sftp.editor_builtin"),
                self.i18n.t("settings_view.sftp.editor_system_default"),
            ]
            .iter()
            .map(String::as_str),
        );
        let placement = oxideterm_gpui_ui::context_menu::clamp_context_menu_position(
            menu.x,
            menu.y,
            f32::from(viewport.width),
            f32::from(viewport.height),
            menu_width,
            ui.size(SFTP_CONTEXT_MENU_MAX_HEIGHT),
            8.0,
        );
        let tree_mode = menu.tree;
        let selected_count = if tree_mode && menu.file.is_some() {
            1
        } else {
            self.sftp_selected_names(menu.pane, cx).len()
        };
        let menu_file = menu.file.clone();
        let tree_download_file = if tree_mode { menu_file.clone() } else { None };
        let tree_delete_file = if tree_mode { menu_file.clone() } else { None };
        let tree_new_folder_base = if tree_mode {
            menu_file.as_ref().map(|file| {
                if file.file_type == SftpFileType::Directory {
                    file.path.clone()
                } else {
                    parent_path(&file.path, true)
                }
            })
        } else {
            None
        };
        let (remote_loading, pair_primary_loading, is_sftp_remote, can_chmod) = {
            let sftp = self.sftp_view().read(cx);
            let target_remote = match menu.pane {
                SftpPane::Local => sftp.pair_primary_remote_id.as_ref(),
                SftpPane::Remote => sftp.current_remote_id.as_ref(),
            };
            let is_sftp_remote = matches!(
                target_remote,
                Some(SftpRemoteId::Node(_) | SftpRemoteId::Standalone(_))
            );
            (
                sftp.remote_loading,
                sftp.pair_primary_loading,
                is_sftp_remote,
                is_sftp_remote && selected_count > 0 && menu.file.is_some(),
            )
        };
        let pane_loading = match menu.pane {
            SftpPane::Local => pair_primary_loading,
            SftpPane::Remote => remote_loading,
        };
        let transfer_loading = remote_loading || pair_primary_loading;
        let direction = if menu.pane == SftpPane::Local {
            SftpTransferDirection::Upload
        } else {
            SftpTransferDirection::Download
        };
        let transfer_label = if menu.pane == SftpPane::Local {
            self.i18n.t("sftp.context.upload")
        } else {
            self.i18n.t("sftp.context.download")
        };
        let popup = if menu.page == SftpContextMenuPage::OpenWith
            && let Some(file) = menu.file.clone()
        {
            let back_menu = menu.clone();
            let mut sorted_editors = self.external_editors.clone();
            sorted_editors.sort_by_key(|editor| !editor.matches_filename(&file.name));
            let mut open_with = context_menu_event_boundary(
                context_menu_content(&self.tokens)
                    .w(px(menu_width))
                    .min_w_0()
                    .when(has_background, |surface| {
                        surface.border_color(sftp_border(theme.border, has_background))
                    }),
            )
            .child(self.render_sftp_action_menu_row(
                LucideIcon::ChevronLeft,
                self.i18n.t("sftp.context.open_with"),
                None,
                false,
                false,
                false,
                has_background,
                move |this, _event, _window, cx| {
                    this.sftp_view().update(cx, |sftp, cx| {
                        sftp.context_menu = Some(SftpContextMenu {
                            page: SftpContextMenuPage::Main,
                            ..back_menu.clone()
                        });
                        cx.notify();
                    });
                },
                cx,
            ))
            .child(context_menu_separator(&self.tokens))
            .child(self.render_sftp_context_menu_guarded_item(
                LucideIcon::FileCode,
                self.i18n.t("settings_view.sftp.editor_builtin"),
                false,
                false,
                pane_loading,
                has_background,
                {
                    let file = file.clone();
                    move |this, _event, _window, cx| {
                        this.send(
                            SftpBrowserRequest::EditFileBuiltIn(menu.pane, file.clone()),
                            None,
                            cx,
                        );
                    }
                },
                cx,
            ))
            .child(self.render_sftp_context_menu_guarded_item(
                LucideIcon::ExternalLink,
                self.i18n.t("settings_view.sftp.editor_system_default"),
                false,
                false,
                pane_loading,
                has_background,
                {
                    let file = file.clone();
                    move |this, _event, _window, cx| {
                        this.send(
                            SftpBrowserRequest::EditFileExternal(
                                menu.pane,
                                file.clone(),
                                oxideterm_sftp::SftpExternalEditTarget::SystemDefault,
                            ),
                            None,
                            cx,
                        );
                    }
                },
                cx,
            ));
            if !sorted_editors.is_empty() {
                open_with = open_with.child(context_menu_separator(&self.tokens));
                for editor in sorted_editors {
                    let matched = editor.matches_filename(&file.name);
                    let target = oxideterm_sftp::SftpExternalEditTarget::Custom {
                        id: editor.id.clone(),
                        name: editor.name.clone(),
                        executable: editor.executable.clone(),
                        args: editor.args.clone(),
                    };
                    let file = file.clone();
                    open_with = open_with.child(self.render_sftp_action_menu_row(
                        LucideIcon::ExternalLink,
                        editor.name,
                        matched.then_some(SftpActionMenuTrailing::Check),
                        pane_loading,
                        matched,
                        true,
                        has_background,
                        move |this, _event, _window, cx| {
                            this.send(
                                SftpBrowserRequest::EditFileExternal(
                                    menu.pane,
                                    file.clone(),
                                    target.clone(),
                                ),
                                None,
                                cx,
                            );
                        },
                        cx,
                    ));
                }
            }
            open_with
        } else {
            context_menu_event_boundary(
                context_menu_content(&self.tokens)
                    .w(px(menu_width))
                    .min_w_0()
                    .when(has_background, |surface| {
                        surface.border_color(sftp_border(theme.border, has_background))
                    }),
            )
            .when(selected_count > 0, |menu_el| {
                menu_el.child(self.render_sftp_context_menu_guarded_item(
                    if menu.pane == SftpPane::Local {
                        LucideIcon::Upload
                    } else {
                        LucideIcon::Download
                    },
                    transfer_label,
                    false,
                    false,
                    transfer_loading,
                    has_background,
                    move |this, _event, _window, cx| {
                        if tree_mode {
                            if let Some(file) = tree_download_file.clone() {
                                this.send(SftpBrowserRequest::TreeDownload(file), None, cx);
                            }
                        } else {
                            this.send(SftpBrowserRequest::Transfer(menu.pane, direction), None, cx);
                        }
                    },
                    cx,
                ))
            })
            .when_some(menu.file.clone(), |menu_el, file| {
                if menu.pane != SftpPane::Remote || file.file_type == SftpFileType::Directory {
                    menu_el
                } else {
                    let can_extract = selected_count == 1
                        && oxideterm_environment::archive::archive_kind(&file.name).is_some_and(
                            |kind| {
                                !cfg!(target_family = "wasm")
                                    || kind == oxideterm_environment::archive::ArchiveKind::Zip
                            },
                        )
                        && !matches!(
                            self.sftp_view().read(cx).current_remote_id.clone(),
                            Some(SftpRemoteId::Ftp(_) | SftpRemoteId::Container(_))
                        );
                    let can_open_with =
                        !cfg!(target_family = "wasm") && is_sftp_remote && selected_count == 1;
                    let is_sqlite_file = !cfg!(target_family = "wasm")
                        && selected_count == 1
                        && std::path::Path::new(&file.name)
                            .extension()
                            .and_then(|ext| ext.to_str())
                            .is_some_and(|ext| {
                                ["db", "sqlite", "sqlite3", "db3", "s3db", "sl3"]
                                    .iter()
                                    .any(|candidate| ext.eq_ignore_ascii_case(candidate))
                            });
                    let open_with_menu = menu.clone();
                    menu_el
                        .child(self.render_sftp_context_menu_guarded_item(
                            LucideIcon::Eye,
                            self.i18n.t("sftp.context.preview"),
                            false,
                            false,
                            pane_loading,
                            has_background,
                            {
                                let file = file.clone();
                                move |this, _event, _window, cx| {
                                    this.send(
                                        SftpBrowserRequest::Preview(menu.pane, file.clone()),
                                        None,
                                        cx,
                                    );
                                }
                            },
                            cx,
                        ))
                        .when(is_sqlite_file, |menu_el| {
                            menu_el.child(self.render_sftp_context_menu_guarded_item(
                                LucideIcon::Database,
                                self.i18n.t("sftp.context.open_in_sqlite"),
                                false,
                                false,
                                pane_loading,
                                has_background,
                                {
                                    let file = file.clone();
                                    move |this, _event, window, cx| {
                                        this.send(
                                            SftpBrowserRequest::OpenInSqlite(
                                                menu.pane,
                                                file.clone(),
                                            ),
                                            Some(window),
                                            cx,
                                        );
                                    }
                                },
                                cx,
                            ))
                        })
                        .when(selected_count == 1, |menu_el| {
                            menu_el.child(self.render_sftp_context_menu_guarded_item(
                                LucideIcon::FileCode,
                                self.i18n.t("sftp.context.edit"),
                                false,
                                false,
                                pane_loading,
                                has_background,
                                {
                                    let file = file.clone();
                                    move |this, _event, _window, cx| {
                                        this.send(
                                            SftpBrowserRequest::EditFile(menu.pane, file.clone()),
                                            None,
                                            cx,
                                        );
                                    }
                                },
                                cx,
                            ))
                        })
                        .when(can_open_with, |menu_el| {
                            menu_el.child(self.render_sftp_action_menu_row(
                                LucideIcon::ExternalLink,
                                self.i18n.t("sftp.context.open_with"),
                                Some(SftpActionMenuTrailing::Chevron),
                                pane_loading,
                                false,
                                false,
                                has_background,
                                move |this, _event, _window, cx| {
                                    this.sftp_view().update(cx, |sftp, cx| {
                                        sftp.context_menu = Some(SftpContextMenu {
                                            page: SftpContextMenuPage::OpenWith,
                                            ..open_with_menu.clone()
                                        });
                                        cx.notify();
                                    });
                                },
                                cx,
                            ))
                        })
                        .when(can_extract, |menu_el| {
                            menu_el.child(self.render_sftp_context_menu_guarded_item(
                                LucideIcon::FolderArchive,
                                self.i18n.t("sftp.context.extract"),
                                false,
                                false,
                                pane_loading,
                                has_background,
                                {
                                    let file = file.clone();
                                    move |this, _event, _window, cx| {
                                        this.send(
                                            SftpBrowserRequest::Extract(file.clone()),
                                            None,
                                            cx,
                                        );
                                        cx.notify();
                                    }
                                },
                                cx,
                            ))
                        })
                }
            })
            .when(menu.file.is_some() && selected_count == 1, |menu_el| {
                menu_el.child(self.render_sftp_context_menu_guarded_item(
                    LucideIcon::Pencil,
                    self.i18n.t("sftp.context.rename"),
                    false,
                    false,
                    pane_loading,
                    has_background,
                    {
                        let file = menu.file.clone();
                        move |this, _event, _window, cx| {
                            if let Some(file) = file.as_ref() {
                                this.sftp_view().update(cx, |sftp, cx| {
                                    sftp.open_rename_dialog(
                                        menu.pane,
                                        file.name.clone(),
                                        tree_mode.then(|| file.path.clone()),
                                        cx,
                                    );
                                });
                            }
                        }
                    },
                    cx,
                ))
            })
            .when(can_chmod, |menu_el| {
                let tree_chmod_file = if tree_mode { menu.file.clone() } else { None };
                menu_el.child(self.render_sftp_context_menu_guarded_item(
                    LucideIcon::Shield,
                    self.i18n.t("sftp.context.permissions"),
                    false,
                    false,
                    pane_loading,
                    has_background,
                    move |this, _event, _window, cx| {
                        let targets = if tree_mode {
                            tree_chmod_file
                                .clone()
                                .map(|file| {
                                    vec![oxideterm_sftp::ChmodTarget {
                                        current_mode: file
                                            .permissions
                                            .as_deref()
                                            .and_then(oxideterm_sftp::parse_octal_permissions),
                                        path: file.path,
                                    }]
                                })
                                .unwrap_or_default()
                        } else {
                            let selected = this.sftp_selected_names(menu.pane, cx);
                            let sftp = this.sftp_view().read(cx);
                            let files = match menu.pane {
                                SftpPane::Local => &sftp.local_files,
                                SftpPane::Remote => &sftp.remote_files,
                            };
                            selected
                                .into_iter()
                                .filter_map(|name| {
                                    files.iter().find(|file| file.name == name).map(|file| {
                                        oxideterm_sftp::ChmodTarget {
                                            current_mode: file
                                                .permissions
                                                .as_deref()
                                                .and_then(oxideterm_sftp::parse_octal_permissions),
                                            path: file.path.clone(),
                                        }
                                    })
                                })
                                .collect()
                        };
                        this.sftp_view().update(cx, |sftp, cx| {
                            sftp.open_permissions_dialog(menu.pane, targets, cx);
                        });
                    },
                    cx,
                ))
            })
            .when_some(menu.file.clone(), |menu_el, file| {
                menu_el.child(self.render_sftp_context_menu_guarded_item(
                    LucideIcon::Copy,
                    self.i18n.t("sftp.context.copy_path"),
                    false,
                    false,
                    pane_loading,
                    has_background,
                    move |this, _event, _window, cx| {
                        let path = if tree_mode && !file.path.is_empty() {
                            file.path.clone()
                        } else {
                            let base = {
                                let sftp = this.sftp_view().read(cx);
                                match menu.pane {
                                    SftpPane::Local => sftp.local_path.clone(),
                                    SftpPane::Remote => sftp.remote_path.clone(),
                                }
                            };
                            join_sftp_path(&base, &file.name)
                        };
                        cx.write_to_clipboard(ClipboardItem::new_string(path));
                    },
                    cx,
                ))
            })
            .when(selected_count > 0, |menu_el| {
                menu_el.child(self.render_sftp_context_menu_guarded_item(
                    LucideIcon::Trash2,
                    self.i18n.t("sftp.context.delete"),
                    true,
                    false,
                    pane_loading,
                    has_background,
                    move |this, _event, _window, cx| {
                        let (files, paths) = if tree_mode {
                            tree_delete_file
                                .clone()
                                .map(|file| (vec![file.name], vec![file.path]))
                                .unwrap_or_default()
                        } else {
                            (this.sftp_selected_names(menu.pane, cx), Vec::new())
                        };
                        this.sftp_view().update(cx, |sftp, cx| {
                            sftp.set_dialog(SftpDialog::Delete {
                                pane: menu.pane,
                                files,
                                paths,
                            });
                            cx.notify();
                        });
                    },
                    cx,
                ))
            })
            .child(context_menu_separator(&self.tokens))
            .child(self.render_sftp_context_menu_guarded_item(
                LucideIcon::FolderOpen,
                self.i18n.t("sftp.context.new_folder"),
                false,
                false,
                pane_loading,
                has_background,
                move |this, _event, _window, cx| {
                    this.sftp_view().update(cx, |sftp, cx| {
                        sftp.open_new_folder_dialog(menu.pane, tree_new_folder_base.clone(), cx);
                    });
                },
                cx,
            ))
        };

        let menu_visible = self.sftp_view().read(cx).context_menu_presence.phase()
            == oxideterm_gpui_ui::motion::ExitPhase::Visible;
        self.workspace_context_menu_backdrop(
            viewport,
            placement,
            oxideterm_gpui_ui::motion::zoom_fade_y(
                &self.tokens,
                "sftp-context-menu-motion",
                div().child(overlay_content_boundary(popup)),
                -4.0,
                0.95,
                gpui::point(0.0, 0.0),
                oxideterm_gpui_ui::motion::MotionDuration::Micro,
                menu_visible,
            ),
            cx,
        )
    }

    fn render_sftp_context_menu_guarded_item(
        &self,
        icon: LucideIcon,
        label: String,
        danger: bool,
        disabled: bool,
        loading: bool,
        has_background: bool,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let disabled = disabled
            || self.sftp_view().read(cx).context_menu_presence.phase()
                == oxideterm_gpui_ui::motion::ExitPhase::Exiting;
        let color = if danger { theme.error } else { theme.text };
        let item =
            div()
                .h(px(ui.size(SFTP_CONTEXT_MENU_ITEM_HEIGHT)))
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .px(px(self.tokens.metrics.ui_menu_item_padding_x))
                .py(px(5.0))
                .rounded(px(self.tokens.radii.md))
                .text_size(px(ui.text_xs))
                .text_color(rgb(color))
                .child(render_lucide_icon(
                    icon,
                    ui.size(SFTP_ICON_SM),
                    if danger {
                        rgb(color)
                    } else {
                        rgba((color << 8) | 0xd9)
                    },
                ))
                .child(div().flex_1().min_w_0().truncate().child(
                    self.render_display_text_with_role(
                        SelectionRole::NonSelectable,
                        "sftp-context-menu",
                        label.clone(),
                        label,
                        color,
                        cx,
                    ),
                ));
        let hover_bg = if danger {
            rgba((theme.error << 8) | 0x1f)
        } else {
            sftp_hover_bg(theme.bg_hover, has_background)
        };
        // SFTP remote refresh/transfer can leave a context menu visible while
        // the backing pane is loading. Route those rows through the shared menu
        // guard so the UI cannot dispatch stale actions.
        self.workspace_context_menu_styled_action(
            item,
            disabled,
            loading,
            ContextMenuActionableStyle {
                hover_background: Some(hover_bg),
                hover_text_color: None,
            },
            |_| {},
            // The action guard already binds the listener to this view. Dismiss the
            // menu in that same event before dispatching the operation.
            move |this, event, window, cx| {
                this.sftp_view()
                    .update(cx, |sftp, cx| sftp.dismiss_context_menu(cx));
                listener(this, event, window, cx);
            },
            cx,
        )
        .into_any_element()
    }

    pub(super) fn render_sftp_bookmark_menu(
        &self,
        menu: SftpBookmarkMenu,
        window: &Window,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let viewport = window.viewport_size();
        let menu_width = oxideterm_gpui_ui::estimate_menu_width(
            &self.tokens,
            ui.size(224.0),
            ui.size(320.0),
            true,
            [
                self.i18n.t("sftp.bookmarks.save_current"),
                self.i18n.t("sftp.bookmarks.empty"),
            ]
            .iter()
            .map(String::as_str),
        );
        let placement = oxideterm_gpui_ui::context_menu::clamp_context_menu_position(
            menu.x,
            menu.y,
            f32::from(viewport.width),
            f32::from(viewport.height),
            menu_width,
            ui.size(SFTP_CONTEXT_MENU_MAX_HEIGHT),
            8.0,
        );
        let Some((save_item, list)) = self.render_sftp_bookmark_sections(
            ui.size(SFTP_CONTEXT_MENU_MAX_HEIGHT)
                - ui.size(SFTP_CONTEXT_MENU_ITEM_HEIGHT)
                - SFTP_CONTEXT_MENU_PADDING * 2.0,
            has_background,
            cx,
        ) else {
            return div().into_any_element();
        };

        let popup = context_menu_event_boundary(
            context_menu_content(&self.tokens)
                .w(px(menu_width))
                .min_w_0()
                .max_h(px(ui.size(SFTP_CONTEXT_MENU_MAX_HEIGHT)))
                .when(has_background, |surface| {
                    surface.border_color(sftp_border(theme.border, has_background))
                })
                .flex()
                .flex_col()
                .child(save_item)
                .child(list),
        );
        self.workspace_context_menu_backdrop(
            viewport,
            placement,
            oxideterm_gpui_ui::motion::popover_zoom_enter(
                &self.tokens,
                "sftp-bookmark-menu-motion",
                div().child(overlay_content_boundary(popup)),
                -6.0,
                gpui::point(0.5, 0.0),
            ),
            cx,
        )
    }

    fn render_sftp_bookmark_sections(
        &self,
        list_max_height: f32,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> Option<(AnyElement, AnyElement)> {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        if self.sftp_view().read(cx).current_remote_id.is_none() {
            return None;
        }
        let pair_mode = self.sftp_pair_primary_remote_id(cx).is_some();
        let (local_path, remote_path) = {
            let sftp = self.sftp_view().read(cx);
            (
                sftp.local_path.trim().to_string(),
                sftp.remote_path.trim().to_string(),
            )
        };
        let can_save = !pair_mode && !local_path.is_empty() && !remote_path.is_empty();
        let style = ContextMenuActionableStyle {
            hover_background: Some(sftp_hover_bg(theme.bg_hover, has_background)),
            hover_text_color: None,
        };

        let save_item = {
            let item = div()
                .h(px(ui.size(SFTP_CONTEXT_MENU_ITEM_HEIGHT)))
                .w_full()
                .flex()
                .flex_row()
                .items_center()
                .gap(px(8.0))
                .px(px(self.tokens.metrics.ui_menu_item_padding_x))
                .py(px(5.0))
                .rounded(px(self.tokens.radii.md))
                .text_size(px(ui.text_xs))
                .text_color(rgb(if can_save {
                    theme.text
                } else {
                    theme.text_muted
                }))
                .child(render_lucide_icon(
                    LucideIcon::Star,
                    ui.size(SFTP_ICON_SM),
                    rgba((theme.text << 8) | 0xd9),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(self.i18n.t("sftp.bookmarks.save_current")),
                );
            self.workspace_context_menu_persistent_styled_action(
                item,
                !can_save,
                false,
                style,
                move |this, _event, _window, cx| {
                    this.send(SftpBrowserRequest::SaveBookmark, None, cx);
                    this.sftp_view().update(cx, |sftp, cx| {
                        sftp.bookmark_menu = None;
                        sftp.action_menu = None;
                        cx.notify();
                    });
                },
                cx,
            )
            .into_any_element()
        };

        let bookmarks = self
            .bookmark_remote_key
            .as_deref()
            .map_or_else(Vec::new, |key| self.bookmarks.read(cx).for_remote(key));
        let rows = if bookmarks.is_empty() {
            vec![self.render_sftp_bookmark_empty_row()]
        } else {
            bookmarks
                .into_iter()
                .map(|bookmark| self.render_sftp_bookmark_row(bookmark, has_background, cx))
                .collect::<Vec<_>>()
        };

        // The popover is content-sized up to `MAX_HEIGHT`; a flex child here
        // would collapse to zero height and hide every saved bookmark row.
        let list = div()
            .max_h(px(
                list_max_height.max(ui.size(SFTP_CONTEXT_MENU_ITEM_HEIGHT))
            ))
            .overflow_y_scrollbar()
            .children(rows)
            .into_any_element();
        Some((save_item, list))
    }

    pub(super) fn render_sftp_action_menu(
        &self,
        menu: SftpActionMenu,
        window: &Window,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let viewport = window.viewport_size();
        let labels = match (menu.kind, menu.page) {
            (_, SftpActionMenuPage::Bookmarks) => vec![
                self.i18n.t("sftp.bookmarks.title"),
                self.i18n.t("sftp.bookmarks.save_current"),
                self.i18n.t("sftp.bookmarks.empty"),
            ],
            (_, SftpActionMenuPage::Sort { .. }) => vec![
                self.i18n.t("sftp.sort.title"),
                self.i18n.t("sftp.sort.by_name"),
                self.i18n.t("sftp.sort.by_size"),
                self.i18n.t("sftp.sort.by_modified"),
                self.i18n.t("sftp.sort.ascending"),
                self.i18n.t("sftp.sort.descending"),
                self.i18n.t("sftp.sort.case_sensitive"),
            ],
            (SftpActionMenuKind::Sidebar, SftpActionMenuPage::Main) => vec![
                self.i18n.t("sftp.toolbar.upload_files"),
                self.i18n.t("sftp.context.new_folder"),
                self.i18n.t("sftp.bookmarks.title"),
                self.i18n.t("sftp.elevation.menu_enable"),
                self.i18n.t("sftp.elevation.menu_exit"),
                self.i18n.t("sftp.toolbar.open_sftp_console"),
                self.i18n.t("sftp.toolbar.follow_terminal_directory"),
                self.i18n.t("sftp.toolbar.reveal_terminal_directory"),
                self.i18n.t("sftp.toolbar.sync_directory_to_terminal"),
                self.i18n.t("sftp.sidebar.pin_server"),
                self.i18n.t("sftp.toolbar.tree_view"),
            ],
            (SftpActionMenuKind::Local, SftpActionMenuPage::Main) => vec![
                self.i18n.t("sftp.toolbar.home"),
                self.i18n.t("sftp.toolbar.show_drives"),
                self.i18n.t("sftp.toolbar.browse_folder"),
                self.i18n.t("sftp.context.new_folder"),
                self.i18n.t("sftp.sort.title"),
                self.i18n.t("sftp.elevation.menu_enable"),
                self.i18n.t("sftp.elevation.menu_exit"),
            ],
            (SftpActionMenuKind::Remote, SftpActionMenuPage::Main) => vec![
                self.i18n.t("sftp.toolbar.home"),
                self.i18n.t("sftp.context.new_folder"),
                self.i18n.t("sftp.bookmarks.sync_browsing_toggle"),
                self.i18n.t("sftp.sort.title"),
                self.i18n.t("sftp.elevation.menu_enable"),
                self.i18n.t("sftp.elevation.menu_exit"),
                self.i18n.t("sftp.toolbar.reveal_terminal_directory"),
                self.i18n.t("sftp.toolbar.sync_directory_to_terminal"),
                self.i18n.t("sftp.toolbar.open_sftp_console"),
            ],
        };
        let menu_width = oxideterm_gpui_ui::estimate_menu_width(
            &self.tokens,
            ui.size(220.0),
            ui.size(320.0),
            true,
            labels.iter().map(String::as_str),
        );
        let placement = oxideterm_gpui_ui::context_menu::clamp_context_menu_position(
            menu.x,
            menu.y,
            f32::from(viewport.width),
            f32::from(viewport.height),
            menu_width,
            ui.size(SFTP_CONTEXT_MENU_MAX_HEIGHT),
            8.0,
        );

        let mut content = context_menu_content(&self.tokens)
            .w(px(menu_width))
            .min_w_0()
            .max_h(px(ui.size(SFTP_CONTEXT_MENU_MAX_HEIGHT)))
            .when(has_background, |surface| {
                surface.border_color(sftp_border(theme.border, has_background))
            })
            .flex()
            .flex_col();

        match (menu.kind, menu.page) {
            (_, SftpActionMenuPage::Bookmarks) => {
                content = content
                    .child(self.render_sftp_action_menu_row(
                        LucideIcon::ChevronLeft,
                        self.i18n.t("sftp.bookmarks.title"),
                        None,
                        false,
                        false,
                        false,
                        has_background,
                        move |this, _event, _window, cx| {
                            this.sftp_view().update(cx, |sftp, cx| {
                                sftp.action_menu = Some(SftpActionMenu {
                                    page: SftpActionMenuPage::Main,
                                    ..menu
                                });
                                cx.notify();
                            });
                        },
                        cx,
                    ))
                    .child(context_menu_separator(&self.tokens));
                if let Some((save_item, list)) = self.render_sftp_bookmark_sections(
                    ui.size(SFTP_CONTEXT_MENU_MAX_HEIGHT)
                        - ui.size(SFTP_CONTEXT_MENU_ITEM_HEIGHT) * 2.0
                        - SFTP_CONTEXT_MENU_PADDING * 2.0
                        - 12.0,
                    has_background,
                    cx,
                ) {
                    content = content.child(save_item).child(list);
                }
            }
            (_, SftpActionMenuPage::Sort { from_main }) => {
                let pane = if menu.kind == SftpActionMenuKind::Local {
                    SftpPane::Local
                } else {
                    SftpPane::Remote
                };
                let persist_sort = menu.kind == SftpActionMenuKind::Sidebar;
                let (active_field, active_direction, case_sensitive) = {
                    let sftp = self.sftp_view().read(cx);
                    match pane {
                        SftpPane::Local => (
                            sftp.local_sort_field,
                            sftp.local_sort_direction,
                            sftp.sort_case_sensitive,
                        ),
                        SftpPane::Remote => (
                            sftp.remote_sort_field,
                            sftp.remote_sort_direction,
                            sftp.sort_case_sensitive,
                        ),
                    }
                };
                if from_main {
                    content = content
                        .child(self.render_sftp_action_menu_row(
                            LucideIcon::ChevronLeft,
                            self.i18n.t("sftp.sort.title"),
                            None,
                            false,
                            false,
                            false,
                            has_background,
                            move |this, _event, _window, cx| {
                                this.sftp_view().update(cx, |sftp, cx| {
                                    sftp.action_menu = Some(SftpActionMenu {
                                        page: SftpActionMenuPage::Main,
                                        ..menu
                                    });
                                    cx.notify();
                                });
                            },
                            cx,
                        ))
                        .child(context_menu_separator(&self.tokens));
                }
                for (field, icon, label_key) in [
                    (
                        SftpSortField::Name,
                        LucideIcon::FileText,
                        "sftp.sort.by_name",
                    ),
                    (
                        SftpSortField::Size,
                        LucideIcon::HardDrive,
                        "sftp.sort.by_size",
                    ),
                    (
                        SftpSortField::Modified,
                        LucideIcon::Clock,
                        "sftp.sort.by_modified",
                    ),
                ] {
                    let selected = active_field == field;
                    content = content.child(self.render_sftp_action_menu_row(
                        icon,
                        self.i18n.t(label_key),
                        selected.then_some(SftpActionMenuTrailing::Check),
                        false,
                        selected,
                        false,
                        has_background,
                        move |this, _event, _window, cx| {
                            let direction = this.sftp_view().update(cx, |sftp, cx| {
                                let direction = match pane {
                                    SftpPane::Local => sftp.local_sort_direction,
                                    SftpPane::Remote => sftp.remote_sort_direction,
                                };
                                if sftp.set_sort(pane, field, direction) {
                                    cx.notify();
                                }
                                direction
                            });
                            if persist_sort {
                                this.send(
                                    SftpBrowserRequest::SetSortPreferences { field, direction },
                                    None,
                                    cx,
                                );
                            }
                        },
                        cx,
                    ));
                }
                content = content.child(context_menu_separator(&self.tokens));
                for (direction, icon, label_key) in [
                    (
                        SftpSortDirection::Asc,
                        LucideIcon::ArrowUp,
                        "sftp.sort.ascending",
                    ),
                    (
                        SftpSortDirection::Desc,
                        LucideIcon::ArrowDown,
                        "sftp.sort.descending",
                    ),
                ] {
                    let selected = active_direction == direction;
                    content = content.child(self.render_sftp_action_menu_row(
                        icon,
                        self.i18n.t(label_key),
                        selected.then_some(SftpActionMenuTrailing::Check),
                        false,
                        selected,
                        false,
                        has_background,
                        move |this, _event, _window, cx| {
                            let field = this.sftp_view().update(cx, |sftp, cx| {
                                let field = match pane {
                                    SftpPane::Local => sftp.local_sort_field,
                                    SftpPane::Remote => sftp.remote_sort_field,
                                };
                                if sftp.set_sort(pane, field, direction) {
                                    cx.notify();
                                }
                                field
                            });
                            if persist_sort {
                                this.send(
                                    SftpBrowserRequest::SetSortPreferences { field, direction },
                                    None,
                                    cx,
                                );
                            }
                        },
                        cx,
                    ));
                }
                content = content.child(context_menu_separator(&self.tokens)).child(
                    self.render_sftp_action_menu_row(
                        LucideIcon::ArrowUpAZ,
                        self.i18n.t("sftp.sort.case_sensitive"),
                        case_sensitive.then_some(SftpActionMenuTrailing::Check),
                        false,
                        case_sensitive,
                        false,
                        has_background,
                        |this, _event, _window, cx| {
                            this.sftp_view().update(cx, |sftp, cx| {
                                let next = !sftp.sort_case_sensitive;
                                if sftp.set_sort_case_sensitive(next) {
                                    cx.notify();
                                }
                            });
                            this.send(SftpBrowserRequest::ToggleSortCaseSensitive, None, cx);
                        },
                        cx,
                    ),
                );
            }
            (SftpActionMenuKind::Sidebar, SftpActionMenuPage::Main) => {
                let pair_mode = self.sftp_pair_primary_remote_id(cx).is_some();
                let (has_remote, can_elevate, is_elevated, remote_path) = {
                    let sftp = self.sftp_view().read(cx);
                    let supports_sudo = !cfg!(target_family = "wasm")
                        && matches!(
                            sftp.current_remote_id,
                            Some(SftpRemoteId::Node(_) | SftpRemoteId::Standalone(_))
                        );
                    (
                        sftp.current_remote_id.is_some(),
                        supports_sudo,
                        sftp.remote_elevation.is_some(),
                        sftp.remote_path.clone(),
                    )
                };
                let sync_target = self.sftp_terminal_sync_target_path(cx);
                let can_sync = self.can_sync_terminal && !sync_target.is_empty();
                let shortcut_hint = self.reveal_terminal_key.clone();

                content = content
                    .child(self.render_sftp_action_menu_row(
                        LucideIcon::Upload,
                        self.i18n.t("sftp.toolbar.upload_files"),
                        None,
                        false,
                        false,
                        true,
                        has_background,
                        |this, _event, _window, cx| {
                            this.send(SftpBrowserRequest::BrowseUploads, None, cx);
                        },
                        cx,
                    ))
                    .child(self.render_sftp_action_menu_row(
                        LucideIcon::FolderPlus,
                        self.i18n.t("sftp.context.new_folder"),
                        None,
                        false,
                        false,
                        true,
                        has_background,
                        |this, _event, _window, cx| {
                            this.sftp_view().update(cx, |sftp, cx| {
                                sftp.open_new_folder_dialog(SftpPane::Remote, None, cx);
                            });
                        },
                        cx,
                    ))
                    .child(self.render_sftp_action_menu_row(
                        LucideIcon::Star,
                        self.i18n.t("sftp.bookmarks.title"),
                        Some(SftpActionMenuTrailing::Chevron),
                        pair_mode || !has_remote,
                        false,
                        false,
                        has_background,
                        move |this, _event, _window, cx| {
                            this.bookmarks
                                .update(cx, |bookmarks, cx| bookmarks.load(cx));
                            this.sftp_view().update(cx, |sftp, cx| {
                                sftp.action_menu = Some(SftpActionMenu {
                                    page: SftpActionMenuPage::Bookmarks,
                                    ..menu
                                });
                                cx.notify();
                            });
                        },
                        cx,
                    ))
                    .when(can_elevate, |menu_el| {
                        menu_el.child(self.render_sftp_action_menu_row(
                            if is_elevated {
                                LucideIcon::ShieldOff
                            } else {
                                LucideIcon::ShieldAlert
                            },
                            if is_elevated {
                                self.i18n.t("sftp.elevation.menu_exit")
                            } else {
                                self.i18n.t("sftp.elevation.menu_enable")
                            },
                            None,
                            false,
                            is_elevated,
                            true,
                            has_background,
                            move |this, _event, window, cx| {
                                let request = if is_elevated {
                                    SftpBrowserRequest::ExitElevate(SftpPane::Remote)
                                } else {
                                    SftpBrowserRequest::OpenElevate(SftpPane::Remote)
                                };
                                this.send(request, Some(window), cx);
                            },
                            cx,
                        ))
                    })
                    .when(self.sftp_console_enabled, |menu_el| {
                        menu_el.child(self.render_sftp_action_menu_row(
                            LucideIcon::Terminal,
                            self.i18n.t("sftp.toolbar.open_sftp_console"),
                            None,
                            false,
                            false,
                            true,
                            has_background,
                            move |this, _event, window, cx| {
                                this.send(
                                    SftpBrowserRequest::OpenSftpConsole(remote_path.clone()),
                                    Some(window),
                                    cx,
                                );
                            },
                            cx,
                        ))
                    })
                    .child(context_menu_separator(&self.tokens))
                    .child(
                        self.render_sftp_action_menu_row(
                            LucideIcon::Link2,
                            self.i18n.t("sftp.toolbar.follow_terminal_directory"),
                            self.follow_terminal_directory
                                .then_some(SftpActionMenuTrailing::Check),
                            false,
                            self.follow_terminal_directory,
                            true,
                            has_background,
                            |this, _event, _window, cx| {
                                this.send(
                                    SftpBrowserRequest::ToggleFollowTerminalDirectory,
                                    None,
                                    cx,
                                );
                            },
                            cx,
                        ),
                    )
                    .child(self.render_sftp_action_menu_row(
                        LucideIcon::FolderInput,
                        self.i18n.t("sftp.toolbar.reveal_terminal_directory"),
                        shortcut_hint.map(SftpActionMenuTrailing::Shortcut),
                        self.terminal_directory.is_none(),
                        false,
                        true,
                        has_background,
                        |this, _event, window, cx| {
                            this.send(SftpBrowserRequest::RevealTerminalDirectory, None, cx);
                            window.focus(&this.focus_handle, cx);
                        },
                        cx,
                    ))
                    .child(self.render_sftp_action_menu_row(
                        LucideIcon::FolderSync,
                        self.i18n.t("sftp.toolbar.sync_directory_to_terminal"),
                        None,
                        !can_sync,
                        false,
                        true,
                        has_background,
                        |this, _event, window, cx| {
                            let path = this.sftp_terminal_sync_target_path(cx);
                            this.send(
                                SftpBrowserRequest::SyncTerminalDirectory(path),
                                Some(window),
                                cx,
                            );
                        },
                        cx,
                    ))
                    .child(
                        self.render_sftp_action_menu_row(
                            LucideIcon::Pin,
                            self.i18n.t("sftp.sidebar.pin_server"),
                            self.embedded_sftp_pinned
                                .then_some(SftpActionMenuTrailing::Check),
                            false,
                            self.embedded_sftp_pinned,
                            true,
                            has_background,
                            |this, _event, _window, cx| {
                                this.send(SftpBrowserRequest::TogglePin, None, cx);
                                cx.notify();
                            },
                            cx,
                        ),
                    )
                    .child(context_menu_separator(&self.tokens))
                    .child(self.render_sftp_action_menu_row(
                        LucideIcon::ListTree,
                        self.i18n.t("sftp.toolbar.tree_view"),
                        self.tree_enabled.then_some(SftpActionMenuTrailing::Check),
                        false,
                        self.tree_enabled,
                        true,
                        has_background,
                        |this, _event, _window, cx| {
                            this.sftp_view().update(cx, |sftp, cx| {
                                sftp.clear_sftp_tree_state();
                                sftp.remote_selected.clear();
                                sftp.remote_last_selected = None;
                                cx.notify();
                            });
                            this.send(SftpBrowserRequest::ToggleTreeMode, None, cx);
                        },
                        cx,
                    ));
            }
            (SftpActionMenuKind::Local, SftpActionMenuPage::Main) => {
                let (can_elevate_local, is_local_elevated) = {
                    let sftp = self.sftp_view().read(cx);
                    let supports_sudo = !cfg!(target_family = "wasm")
                        && matches!(
                            sftp.pair_primary_remote_id,
                            Some(SftpRemoteId::Node(_) | SftpRemoteId::Standalone(_))
                        );
                    (supports_sudo, sftp.pair_primary_elevation.is_some())
                };
                let show_drives =
                    !cfg!(target_family = "wasm") && self.sftp_pair_primary_remote_id(cx).is_none();
                #[cfg(target_family = "wasm")]
                let browse_local = self.device_folder_picker;
                #[cfg(not(target_family = "wasm"))]
                let browse_local = self.sftp_pair_primary_remote_id(cx).is_none();

                content = content
                    .child(self.render_sftp_action_menu_row(
                        LucideIcon::Home,
                        self.i18n.t("sftp.toolbar.home"),
                        None,
                        false,
                        false,
                        true,
                        has_background,
                        |this, _event, _window, cx| {
                            this.navigate_path(SftpPane::Local, "~", cx);
                            cx.notify();
                        },
                        cx,
                    ))
                    .when(show_drives, |menu_el| {
                        menu_el.child(self.render_sftp_action_menu_row(
                            LucideIcon::HardDrive,
                            self.i18n.t("sftp.toolbar.show_drives"),
                            None,
                            false,
                            false,
                            true,
                            has_background,
                            |this, _event, _window, cx| {
                                this.sftp_view().update(cx, |sftp, cx| {
                                    sftp.open_drives(cx);
                                });
                            },
                            cx,
                        ))
                    })
                    .when(browse_local, |menu_el| {
                        menu_el.child(self.render_sftp_action_menu_row(
                            LucideIcon::FolderOpen,
                            self.i18n.t("sftp.toolbar.browse_folder"),
                            None,
                            false,
                            false,
                            true,
                            has_background,
                            |this, _event, _window, cx| {
                                this.send(SftpBrowserRequest::BrowseFolder, None, cx);
                            },
                            cx,
                        ))
                    })
                    .child(context_menu_separator(&self.tokens))
                    .child(self.render_sftp_action_menu_row(
                        LucideIcon::FolderPlus,
                        self.i18n.t("sftp.context.new_folder"),
                        None,
                        false,
                        false,
                        true,
                        has_background,
                        |this, _event, _window, cx| {
                            this.sftp_view().update(cx, |sftp, cx| {
                                sftp.open_new_folder_dialog(SftpPane::Local, None, cx);
                            });
                        },
                        cx,
                    ))
                    .child(context_menu_separator(&self.tokens))
                    .child(self.render_sftp_action_menu_row(
                        LucideIcon::ArrowUpDown,
                        self.i18n.t("sftp.sort.title"),
                        Some(SftpActionMenuTrailing::Chevron),
                        false,
                        false,
                        false,
                        has_background,
                        move |this, _event, _window, cx| {
                            this.sftp_view().update(cx, |sftp, cx| {
                                sftp.action_menu = Some(SftpActionMenu {
                                    page: SftpActionMenuPage::Sort { from_main: true },
                                    ..menu
                                });
                                cx.notify();
                            });
                        },
                        cx,
                    ))
                    .when(can_elevate_local, |menu_el| {
                        menu_el.child(context_menu_separator(&self.tokens)).child(
                            self.render_sftp_action_menu_row(
                                if is_local_elevated {
                                    LucideIcon::ShieldOff
                                } else {
                                    LucideIcon::ShieldAlert
                                },
                                if is_local_elevated {
                                    self.i18n.t("sftp.elevation.menu_exit")
                                } else {
                                    self.i18n.t("sftp.elevation.menu_enable")
                                },
                                None,
                                false,
                                is_local_elevated,
                                true,
                                has_background,
                                move |this, _event, window, cx| {
                                    let request = if is_local_elevated {
                                        SftpBrowserRequest::ExitElevate(SftpPane::Local)
                                    } else {
                                        SftpBrowserRequest::OpenElevate(SftpPane::Local)
                                    };
                                    this.send(request, Some(window), cx);
                                },
                                cx,
                            ),
                        )
                    });
            }
            (SftpActionMenuKind::Remote, SftpActionMenuPage::Main) => {
                let pair_mode = self.sftp_pair_primary_remote_id(cx).is_some();
                let (
                    is_ssh_node,
                    can_open_console,
                    can_elevate,
                    is_elevated,
                    sync_browsing,
                    remote_path,
                ) = {
                    let sftp = self.sftp_view().read(cx);
                    let is_node = matches!(sftp.current_remote_id, Some(SftpRemoteId::Node(_)));
                    let supports_ssh_sftp = matches!(
                        sftp.current_remote_id,
                        Some(SftpRemoteId::Node(_) | SftpRemoteId::Standalone(_))
                    );
                    let can_console = self.sftp_console_enabled && supports_ssh_sftp;
                    (
                        is_node,
                        can_console,
                        !cfg!(target_family = "wasm") && supports_ssh_sftp,
                        sftp.remote_elevation.is_some(),
                        sftp.sync_browsing,
                        sftp.remote_path.clone(),
                    )
                };
                let sync_target = self.sftp_terminal_sync_target_path(cx);
                let can_sync = self.can_sync_terminal && !sync_target.is_empty();
                let shortcut_hint = self.reveal_terminal_key.clone();

                content = content
                    .child(self.render_sftp_action_menu_row(
                        LucideIcon::Home,
                        self.i18n.t("sftp.toolbar.home"),
                        None,
                        false,
                        false,
                        true,
                        has_background,
                        |this, _event, _window, cx| {
                            this.navigate_path(SftpPane::Remote, "~", cx);
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.render_sftp_action_menu_row(
                        LucideIcon::FolderPlus,
                        self.i18n.t("sftp.context.new_folder"),
                        None,
                        false,
                        false,
                        true,
                        has_background,
                        |this, _event, _window, cx| {
                            this.sftp_view().update(cx, |sftp, cx| {
                                sftp.open_new_folder_dialog(SftpPane::Remote, None, cx);
                            });
                        },
                        cx,
                    ))
                    .when(!pair_mode, |menu_el| {
                        menu_el.child(context_menu_separator(&self.tokens)).child(
                            self.render_sftp_action_menu_row(
                                LucideIcon::Link2,
                                self.i18n.t("sftp.bookmarks.sync_browsing_toggle"),
                                sync_browsing.then_some(SftpActionMenuTrailing::Check),
                                false,
                                sync_browsing,
                                true,
                                has_background,
                                |this, _event, _window, cx| {
                                    this.sftp_view().update(cx, |sftp, cx| {
                                        sftp.sync_browsing = !sftp.sync_browsing;
                                        cx.notify();
                                    });
                                },
                                cx,
                            ),
                        )
                    })
                    .when(pair_mode, |menu_el| {
                        menu_el.child(context_menu_separator(&self.tokens))
                    })
                    .child(self.render_sftp_action_menu_row(
                        LucideIcon::ArrowUpDown,
                        self.i18n.t("sftp.sort.title"),
                        Some(SftpActionMenuTrailing::Chevron),
                        false,
                        false,
                        false,
                        has_background,
                        move |this, _event, _window, cx| {
                            this.sftp_view().update(cx, |sftp, cx| {
                                sftp.action_menu = Some(SftpActionMenu {
                                    page: SftpActionMenuPage::Sort { from_main: true },
                                    ..menu
                                });
                                cx.notify();
                            });
                        },
                        cx,
                    ))
                    .when(is_ssh_node || can_open_console || can_elevate, |menu_el| {
                        menu_el
                            .child(context_menu_separator(&self.tokens))
                            .when(can_elevate, |inner| {
                                inner.child(self.render_sftp_action_menu_row(
                                    if is_elevated {
                                        LucideIcon::ShieldOff
                                    } else {
                                        LucideIcon::ShieldAlert
                                    },
                                    if is_elevated {
                                        self.i18n.t("sftp.elevation.menu_exit")
                                    } else {
                                        self.i18n.t("sftp.elevation.menu_enable")
                                    },
                                    None,
                                    false,
                                    is_elevated,
                                    true,
                                    has_background,
                                    move |this, _event, window, cx| {
                                        let request = if is_elevated {
                                            SftpBrowserRequest::ExitElevate(SftpPane::Remote)
                                        } else {
                                            SftpBrowserRequest::OpenElevate(SftpPane::Remote)
                                        };
                                        this.send(request, Some(window), cx);
                                    },
                                    cx,
                                ))
                            })
                            .when(is_ssh_node, |inner| {
                                inner
                                    .child(self.render_sftp_action_menu_row(
                                        LucideIcon::FolderInput,
                                        self.i18n.t("sftp.toolbar.reveal_terminal_directory"),
                                        shortcut_hint.map(SftpActionMenuTrailing::Shortcut),
                                        self.terminal_directory.is_none(),
                                        false,
                                        true,
                                        has_background,
                                        |this, _event, window, cx| {
                                            this.send(
                                                SftpBrowserRequest::RevealTerminalDirectory,
                                                None,
                                                cx,
                                            );
                                            window.focus(&this.focus_handle, cx);
                                        },
                                        cx,
                                    ))
                                    .child(self.render_sftp_action_menu_row(
                                        LucideIcon::FolderSync,
                                        self.i18n.t("sftp.toolbar.sync_directory_to_terminal"),
                                        None,
                                        !can_sync,
                                        false,
                                        true,
                                        has_background,
                                        |this, _event, window, cx| {
                                            let path = this.sftp_terminal_sync_target_path(cx);
                                            this.send(
                                                SftpBrowserRequest::SyncTerminalDirectory(path),
                                                Some(window),
                                                cx,
                                            );
                                        },
                                        cx,
                                    ))
                            })
                            .when(can_open_console, |inner| {
                                inner.child(self.render_sftp_action_menu_row(
                                    LucideIcon::Terminal,
                                    self.i18n.t("sftp.toolbar.open_sftp_console"),
                                    None,
                                    false,
                                    false,
                                    true,
                                    has_background,
                                    move |this, _event, window, cx| {
                                        this.send(
                                            SftpBrowserRequest::OpenSftpConsole(
                                                remote_path.clone(),
                                            ),
                                            Some(window),
                                            cx,
                                        );
                                    },
                                    cx,
                                ))
                            })
                    });
            }
        }

        let popup = context_menu_event_boundary(content);
        self.workspace_context_menu_backdrop(
            viewport,
            placement,
            oxideterm_gpui_ui::motion::popover_zoom_enter(
                &self.tokens,
                "sftp-action-menu-motion",
                div().child(overlay_content_boundary(popup)),
                -6.0,
                gpui::point(0.5, 0.0),
            ),
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn render_sftp_action_menu_row(
        &self,
        icon: LucideIcon,
        label: String,
        trailing: Option<SftpActionMenuTrailing>,
        disabled: bool,
        active: bool,
        dismiss_on_click: bool,
        has_background: bool,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let color = if disabled {
            theme.text_muted
        } else if active {
            theme.accent
        } else {
            theme.text
        };
        let mut item = div()
            .h(px(ui.size(SFTP_CONTEXT_MENU_ITEM_HEIGHT)))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(self.tokens.metrics.ui_menu_item_padding_x))
            .py(px(5.0))
            .rounded(px(self.tokens.radii.md))
            .text_size(px(ui.text_xs))
            .text_color(rgb(color))
            .child(render_lucide_icon(
                icon,
                ui.size(SFTP_ICON_SM),
                if active {
                    rgb(theme.accent)
                } else {
                    rgba((color << 8) | 0xd9)
                },
            ))
            .child(div().flex_1().min_w_0().truncate().child(label));

        if let Some(trailing) = trailing {
            item = match trailing {
                SftpActionMenuTrailing::Check => item.child(render_lucide_icon(
                    LucideIcon::Check,
                    ui.size(SFTP_ICON_SM),
                    rgb(theme.accent),
                )),
                SftpActionMenuTrailing::Chevron => item.child(render_lucide_icon(
                    LucideIcon::ChevronRight,
                    ui.size(SFTP_ICON_SM),
                    rgb(theme.text_muted),
                )),
                SftpActionMenuTrailing::Shortcut(combo) => item.child(
                    div()
                        .flex_none()
                        .text_size(px(ui.text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(combo),
                ),
            };
        }

        self.workspace_context_menu_persistent_styled_action(
            item,
            disabled,
            false,
            ContextMenuActionableStyle {
                hover_background: Some(sftp_hover_bg(theme.bg_hover, has_background)),
                hover_text_color: None,
            },
            move |this, event, window, cx| {
                if dismiss_on_click {
                    this.sftp_view()
                        .update(cx, |sftp, cx| sftp.dismiss_context_menu(cx));
                }
                listener(this, event, window, cx);
            },
            cx,
        )
        .into_any_element()
    }

    fn render_sftp_bookmark_empty_row(&self) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        div()
            .h(px(ui.size(SFTP_CONTEXT_MENU_ITEM_HEIGHT)))
            .w_full()
            .flex()
            .items_center()
            .px(px(12.0))
            .text_size(px(ui.text_xs))
            .text_color(rgb(theme.text_muted))
            .child(self.i18n.t("sftp.bookmarks.empty"))
            .into_any_element()
    }

    fn render_sftp_bookmark_row(
        &self,
        bookmark: SftpPathBookmark,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let style = ContextMenuActionableStyle {
            hover_background: Some(sftp_hover_bg(theme.bg_hover, has_background)),
            hover_text_color: None,
        };
        let row_bookmark = bookmark.clone();
        let edit_bookmark = bookmark.clone();
        let sync_id = bookmark.id.clone();
        let delete_id = bookmark.id;
        let missing_local = !self.sidebar && local_bookmark_dir_missing(&bookmark.local_path);

        let tokens = self.tokens;
        let tooltip = self.i18n.t(if bookmark.sync_browsing {
            "sftp.bookmarks.disable_sync_browsing"
        } else {
            "sftp.bookmarks.enable_sync_browsing"
        });
        let row_preview_tooltip = {
            let mut lines = vec![
                bookmark.name.clone(),
                format!(
                    "{}  {}",
                    self.i18n.t("sftp.bookmarks.local_path_label"),
                    bookmark.local_path
                ),
                format!(
                    "{}  {}",
                    self.i18n.t("sftp.bookmarks.remote_path_label"),
                    bookmark.remote_path
                ),
                self.i18n.t(if bookmark.sync_browsing {
                    "sftp.bookmarks.sync_on_hint"
                } else {
                    "sftp.bookmarks.sync_off_hint"
                }),
            ];
            if missing_local {
                lines.push(self.i18n.t("sftp.bookmarks.local_missing_hint"));
            }
            lines.join("\n")
        };
        let sync = icon_button(
            &tokens,
            render_lucide_icon(
                LucideIcon::Link2,
                ui.size(SFTP_ICON_SM),
                rgb(if bookmark.sync_browsing {
                    theme.accent
                } else {
                    theme.text_muted
                }),
            ),
            IconButtonOptions::opaque_toolbar(20.0, ButtonRadius::Sm),
        )
        .id((gpui::ElementId::from("sftp-bookmark-sync"), sync_id.clone()))
        .tooltip(move |_, cx| {
            oxideterm_gpui_ui::tooltip::tooltip_view(tokens, tooltip.clone(), None, cx)
        })
        .flex_none()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                this.send(
                    SftpBrowserRequest::ToggleBookmarkSyncBrowsing(sync_id.clone()),
                    None,
                    cx,
                );
                cx.stop_propagation();
            }),
        );

        let pencil = div()
            .flex_none()
            .size(px(20.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(self.tokens.radii.sm))
            .cursor_pointer()
            .hover(|row| row.bg(sftp_hover_bg(theme.bg_hover, has_background)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    this.sftp_view().update(cx, |sftp, cx| {
                        sftp.open_bookmark_edit_dialog(&edit_bookmark, false, missing_local, cx);
                    });
                    cx.stop_propagation();
                }),
            )
            .child(render_lucide_icon(
                LucideIcon::Pencil,
                ui.size(SFTP_ICON_SM),
                rgb(theme.text_muted),
            ));

        let trash = div()
            .flex_none()
            .size(px(20.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(self.tokens.radii.sm))
            .cursor_pointer()
            .hover(|row| row.bg(rgba((theme.error << 8) | 0x1f)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    this.send(
                        SftpBrowserRequest::RemoveBookmark(delete_id.clone()),
                        None,
                        cx,
                    );
                    // Deleting keeps the popover open so the remaining list is visible.
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .child(render_lucide_icon(
                LucideIcon::Trash2,
                ui.size(SFTP_ICON_SM),
                rgb(theme.error),
            ));

        let row = div()
            .h(px(ui.size(SFTP_CONTEXT_MENU_ITEM_HEIGHT)))
            .w_full()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(self.tokens.metrics.ui_menu_item_padding_x))
            .py(px(5.0))
            .rounded(px(self.tokens.radii.md))
            .text_size(px(ui.text_xs))
            .text_color(rgb(theme.text))
            .child(
                div()
                    .id((
                        gpui::ElementId::from("sftp-bookmark-row"),
                        row_bookmark.id.clone(),
                    ))
                    .tooltip(move |_, cx| {
                        oxideterm_gpui_ui::tooltip::tooltip_view(
                            tokens,
                            row_preview_tooltip.clone(),
                            None,
                            cx,
                        )
                    })
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap(px(8.0))
                    .child(render_lucide_icon(
                        if missing_local {
                            LucideIcon::AlertTriangle
                        } else {
                            LucideIcon::Star
                        },
                        ui.size(SFTP_ICON_SM),
                        rgb(if missing_local {
                            theme.warning
                        } else {
                            theme.text_muted
                        }),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .truncate()
                            .child(row_bookmark.name.clone()),
                    ),
            )
            .child(sync)
            .child(pencil)
            .child(trash);

        self.workspace_context_menu_persistent_styled_action(
            row,
            false,
            false,
            style,
            move |this, _event, _window, cx| {
                let load = this.sftp_view().update(cx, |sftp, cx| {
                    if sftp.pair_primary_remote_id.is_some() {
                        return None;
                    }
                    // A bookmark supplies both destinations; neither is relative to the old pair.
                    if !missing_local {
                        sftp.change_path(
                            SftpPane::Local,
                            row_bookmark.local_path.clone(),
                            None,
                            cx,
                        );
                    }
                    let load = sftp.change_path(
                        SftpPane::Remote,
                        row_bookmark.remote_path.clone(),
                        None,
                        cx,
                    );
                    sftp.sync_browsing = row_bookmark.sync_browsing && !this.sidebar;
                    if missing_local {
                        sftp.open_bookmark_edit_dialog(&row_bookmark, false, true, cx);
                    } else {
                        sftp.bookmark_menu = None;
                        sftp.action_menu = None;
                    }
                    Some(load)
                });
                if let Some(load) = load {
                    this.apply_path_load(load, cx);
                }
            },
            cx,
        )
        .into_any_element()
    }
}

enum SftpActionMenuTrailing {
    Check,
    Chevron,
    Shortcut(String),
}

fn local_bookmark_dir_missing(path: &str) -> bool {
    #[cfg(target_family = "wasm")]
    {
        let _ = path;
        false
    }
    #[cfg(not(target_family = "wasm"))]
    {
        let trimmed = path.trim();
        if trimmed.is_empty() {
            return true;
        }
        let home_dir = || {
            std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(std::path::PathBuf::from)
        };
        let expanded = if trimmed == "~" {
            home_dir().unwrap_or_else(|| std::path::PathBuf::from(trimmed))
        } else if let Some(rest) = trimmed
            .strip_prefix("~/")
            .or_else(|| trimmed.strip_prefix("~\\"))
        {
            home_dir()
                .map(|home| home.join(rest))
                .unwrap_or_else(|| std::path::PathBuf::from(trimmed))
        } else {
            std::path::PathBuf::from(trimmed)
        };
        !expanded.is_dir()
    }
}
