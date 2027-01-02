mod properties;
use super::*;
use oxideterm_gpui_ui::context_menu::{context_menu_content, context_menu_separator};

mod preview;

fn file_manager_dialog_exit_shield() -> AnyElement {
    // Rich preview payloads remain mounted only for painting during exit.
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .occlude()
        .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
            cx.stop_propagation();
        })
        .on_scroll(|_event, _window, cx| cx.stop_propagation())
        .into_any_element()
}

#[cfg(target_family = "wasm")]
const HOST_FILE_ACTION: (LucideIcon, &str) = (LucideIcon::Download, "fileManager.download");
#[cfg(not(target_family = "wasm"))]
const HOST_FILE_ACTION: (LucideIcon, &str) = (LucideIcon::ExternalLink, "fileManager.openExternal");

impl FileManagerView {
    fn perform_host_file_action(&mut self, path: &str, cx: &mut Context<Self>) {
        let fs = &self.file_manager.read(cx).fs;
        #[cfg(target_family = "wasm")]
        let result = fs.download(path);
        #[cfg(not(target_family = "wasm"))]
        let result = crate::filesystem::FileIo::Ready(fs.open_external(path));
        if let Some(task) = result.deliver(self, cx, |this, result, cx| {
            if let Err(error) = result {
                this.push_file_manager_toast(
                    this.i18n.t("fileManager.error"),
                    Some(this.i18n.t(&error)),
                    FileManagerNoticeKind::Error,
                    cx,
                );
            }
        }) {
            task.detach();
        }
    }

    pub(super) fn render_file_manager_context_menu(
        &self,
        menu: FileManagerContextMenu,
        window: &Window,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let (selected_count, menu_loading, has_clipboard) = {
            let file_manager = self.file_manager.read(cx);
            (
                file_manager.selected.len(),
                file_manager.loading
                    || file_manager
                        .operation_progress
                        .as_ref()
                        .is_some_and(|progress| progress.active),
                file_manager.clipboard.is_some() && !file_manager.busy(),
            )
        };
        let mut rows: Vec<AnyElement> = Vec::with_capacity(20);
        let mut item_count = 0usize;
        let mut separator_count = 0usize;
        if let Some(file) = menu.file.clone() {
            if file.file_type == LocalFileType::Directory {
                rows.push(self.render_file_manager_context_menu_item(
                    LucideIcon::FolderOpen,
                    self.i18n.t("fileManager.open"),
                    false,
                    has_background,
                    move |this, _event, _window, cx| {
                        this.set_file_manager_path(file.path.clone(), cx);
                    },
                    cx,
                ));
                item_count += 1;
            } else {
                rows.push(self.render_file_manager_context_menu_item(
                    HOST_FILE_ACTION.0,
                    self.i18n.t(HOST_FILE_ACTION.1),
                    false,
                    has_background,
                    {
                        let file = file.clone();
                        move |this, _event, _window, cx| {
                            this.perform_host_file_action(&file.path, cx);
                        }
                    },
                    cx,
                ));
                rows.push(self.render_file_manager_context_menu_item(
                    LucideIcon::Eye,
                    self.i18n.t("fileManager.preview"),
                    false,
                    has_background,
                    move |this, _event, _window, cx| {
                        this.open_file_manager_preview(file.clone(), cx);
                    },
                    cx,
                ));
                item_count += 2;
            }
        }
        #[cfg(not(target_family = "wasm"))]
        if menu.file.is_some() {
            rows.push(self.render_file_manager_context_menu_item(
                LucideIcon::FolderOpen,
                self.i18n.t("fileManager.revealInFileManager"),
                false,
                has_background,
                {
                    let file = menu.file.clone();
                    move |this, _event, _window, cx| {
                        if let Some(file) = file.as_ref()
                            && let Err(error) = this.file_manager.read(cx).fs.reveal(&file.path)
                        {
                            this.push_file_manager_toast(
                                this.i18n.t("fileManager.error"),
                                Some(error),
                                FileManagerNoticeKind::Error,
                                cx,
                            );
                        }
                    }
                },
                cx,
            ));
            item_count += 1;
        }
        if selected_count > 0 {
            rows.push(self.render_file_manager_separator(has_background));
            separator_count += 1;
            rows.push(self.render_file_manager_context_menu_guarded_item(
                LucideIcon::Copy,
                self.i18n.t("fileManager.copy"),
                false,
                false,
                menu_loading,
                has_background,
                |this, _event, _window, cx| {
                    this.copy_file_manager_selection(false, cx);
                },
                cx,
            ));
            rows.push(self.render_file_manager_context_menu_guarded_item(
                LucideIcon::Scissors,
                self.i18n.t("fileManager.cut"),
                false,
                !self.selection_can_move(cx),
                menu_loading,
                has_background,
                |this, _event, _window, cx| {
                    this.copy_file_manager_selection(true, cx);
                },
                cx,
            ));
            rows.push(self.render_file_manager_context_menu_guarded_item(
                LucideIcon::Copy,
                self.i18n.t("fileManager.duplicate"),
                false,
                false,
                menu_loading,
                has_background,
                |this, _event, _window, cx| {
                    this.duplicate_file_manager_selection(cx);
                },
                cx,
            ));
            rows.push(self.render_file_manager_context_menu_guarded_item(
                LucideIcon::FileArchive,
                self.i18n.t("fileManager.compress"),
                false,
                false,
                menu_loading,
                has_background,
                |this, _event, _window, cx| {
                    this.compress_file_manager_selection(cx);
                },
                cx,
            ));
            item_count += 4;
        }
        if selected_count == 1
            && menu
                .file
                .as_ref()
                .is_some_and(|file| self.file_manager.read(cx).fs.can_extract(&file.name))
        {
            rows.push(self.render_file_manager_context_menu_guarded_item(
                LucideIcon::FolderArchive,
                self.i18n.t("fileManager.extract"),
                false,
                false,
                menu_loading,
                has_background,
                |this, _event, _window, cx| {
                    this.extract_selected_file_manager_archive(cx);
                },
                cx,
            ));
            item_count += 1;
        }
        if has_clipboard {
            rows.push(self.render_file_manager_context_menu_guarded_item(
                LucideIcon::ClipboardPaste,
                self.i18n.t("fileManager.paste"),
                false,
                false,
                menu_loading,
                has_background,
                |this, _event, _window, cx| {
                    this.paste_file_manager_clipboard(cx);
                },
                cx,
            ));
            item_count += 1;
        }
        if selected_count == 1 {
            rows.push(self.render_file_manager_context_menu_guarded_item(
                LucideIcon::Pencil,
                self.i18n.t("fileManager.rename"),
                false,
                !self.selection_can_move(cx),
                menu_loading,
                has_background,
                {
                    let file = menu.file.clone();
                    move |this, _event, _window, cx| {
                        if let Some(file) = file.as_ref() {
                            this.open_file_manager_rename_dialog(file.name.clone(), cx);
                        }
                    }
                },
                cx,
            ));
            rows.push(self.render_file_manager_context_menu_item(
                LucideIcon::Copy,
                self.i18n.t("fileManager.copyPath"),
                false,
                has_background,
                |this, _event, _window, cx| {
                    this.copy_file_manager_path_to_clipboard(false, cx);
                },
                cx,
            ));
            rows.push(self.render_file_manager_context_menu_item(
                LucideIcon::FileText,
                self.i18n.t("fileManager.copyName"),
                false,
                has_background,
                |this, _event, _window, cx| {
                    this.copy_file_manager_path_to_clipboard(true, cx);
                },
                cx,
            ));
            item_count += 3;
        }
        if selected_count > 0 {
            rows.push(self.render_file_manager_context_menu_item(
                LucideIcon::Info,
                self.i18n.t("fileManager.properties"),
                false,
                has_background,
                {
                    let file = menu.file.clone();
                    move |this, _event, _window, cx| {
                        if let Some(file) = file
                            .clone()
                            .or_else(|| this.single_selected_file_manager_file(cx))
                        {
                            this.open_file_manager_properties(file, cx);
                        }
                    }
                },
                cx,
            ));
            rows.push(self.render_file_manager_context_menu_guarded_item(
                LucideIcon::Trash2,
                self.i18n.t("fileManager.delete"),
                true,
                false,
                menu_loading,
                has_background,
                |this, _event, _window, cx| {
                    this.open_file_manager_delete_dialog(cx);
                },
                cx,
            ));
            item_count += 2;
        }
        rows.push(self.render_file_manager_separator(has_background));
        separator_count += 1;
        rows.push(self.render_file_manager_context_menu_guarded_item(
            LucideIcon::FolderPlus,
            self.i18n.t("fileManager.newFolder"),
            false,
            false,
            menu_loading,
            has_background,
            |this, _event, _window, cx| {
                this.open_file_manager_new_folder_dialog(cx);
            },
            cx,
        ));
        rows.push(self.render_file_manager_context_menu_guarded_item(
            LucideIcon::FilePlus,
            self.i18n.t("fileManager.newFile"),
            false,
            false,
            menu_loading,
            has_background,
            |this, _event, _window, cx| {
                this.open_file_manager_new_file_dialog(cx);
            },
            cx,
        ));
        rows.push(self.render_file_manager_context_menu_item(
            LucideIcon::Check,
            self.i18n.t("fileManager.selectAll"),
            false,
            has_background,
            |this, _event, _window, cx| {
                this.select_all_file_manager_files(cx);
            },
            cx,
        ));
        rows.push(self.render_file_manager_context_menu_item(
            LucideIcon::RefreshCw,
            self.i18n.t("fileManager.refresh"),
            false,
            has_background,
            |this, _event, _window, cx| {
                this.refresh_file_manager_with_drives(cx);
            },
            cx,
        ));
        if !cfg!(target_family = "wasm") {
            rows.push(self.render_file_manager_context_menu_item(
                LucideIcon::HardDrive,
                self.i18n.t("fileManager.showDrives"),
                false,
                has_background,
                |this, _event, _window, cx| {
                    this.open_file_manager_drives_dialog(cx);
                },
                cx,
            ));
            item_count += 1;
        }
        item_count += 4;

        let viewport = window.viewport_size();
        let viewport_height = f32::from(viewport.height);
        // Clamp only to the usable viewport height instead of a 520px ceiling that clipped the bottom row.
        let max_height =
            (viewport_height - FILE_MANAGER_CONTEXT_MENU_VIEWPORT_MARGIN * 2.0).max(180.0);
        let vertical_chrome = self.tokens.metrics.ui_menu_padding * 2.0 + 2.0;
        let estimated_height = (item_count as f32) * FILE_MANAGER_CONTEXT_MENU_ITEM_HEIGHT
            + (separator_count as f32)
                * oxideterm_gpui_ui::context_menu::context_menu_separator_height_estimate(
                    &self.tokens,
                )
            + vertical_chrome;
        let menu_width = oxideterm_gpui_ui::estimate_menu_width(
            &self.tokens,
            FILE_MANAGER_CONTEXT_MENU_WIDTH,
            300.0,
            true,
            [
                self.i18n.t("fileManager.open"),
                self.i18n.t(HOST_FILE_ACTION.1),
                self.i18n.t("fileManager.preview"),
                self.i18n.t("fileManager.extract"),
                self.i18n.t("fileManager.compress"),
                self.i18n.t("fileManager.copy"),
                self.i18n.t("fileManager.cut"),
                self.i18n.t("fileManager.paste"),
                self.i18n.t("fileManager.rename"),
                self.i18n.t("fileManager.properties"),
                self.i18n.t("fileManager.delete"),
                self.i18n.t("fileManager.newFolder"),
                self.i18n.t("fileManager.newFile"),
                self.i18n.t("fileManager.selectAll"),
                self.i18n.t("fileManager.refresh"),
                self.i18n.t("fileManager.showDrives"),
            ]
            .iter()
            .map(String::as_str),
        );
        let placement = browser_behavior::clamp_context_menu_position(
            menu.x,
            menu.y,
            f32::from(viewport.width),
            viewport_height,
            menu_width,
            estimated_height.min(max_height),
            FILE_MANAGER_CONTEXT_MENU_VIEWPORT_MARGIN,
        );
        let inner_max_height = (max_height - vertical_chrome).max(120.0);
        let popup = context_menu_event_boundary(
            context_menu_content(&self.tokens)
                .w(px(menu_width))
                .min_w_0()
                .max_h(px(max_height))
                .when(has_background, |surface| {
                    surface.border_color(file_manager_border(theme.border, has_background))
                })
                .flex()
                .flex_col()
                .child(
                    div()
                        .w_full()
                        .max_h(px(inner_max_height))
                        .overflow_y_scrollbar()
                        .flex()
                        .flex_col()
                        .children(rows),
                ),
        );

        let menu_visible = self.file_manager.read(cx).context_menu_presence.phase()
            == oxideterm_gpui_ui::motion::ExitPhase::Visible;
        self.workspace_context_menu_backdrop(
            deferred(
                anchored()
                    .anchor(Corner::TopLeft)
                    .position(gpui::point(px(placement.x), px(placement.y)))
                    .position_mode(AnchoredPositionMode::Window)
                    .child(oxideterm_gpui_ui::motion::zoom_fade_y(
                        &self.tokens,
                        "file-manager-context-menu-motion",
                        div().child(overlay_content_boundary(popup)),
                        -4.0,
                        0.95,
                        gpui::point(0.0, 0.0),
                        oxideterm_gpui_ui::motion::MotionDuration::Micro,
                        menu_visible,
                    )),
            )
            .with_priority(oxideterm_gpui_ui::modal::TAURI_POPOVER_LAYER_PRIORITY),
            cx,
        )
        .into_any_element()
    }

    fn render_file_manager_context_menu_item(
        &self,
        icon: LucideIcon,
        label: String,
        danger: bool,
        has_background: bool,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.render_file_manager_context_menu_guarded_item(
            icon,
            label,
            danger,
            false,
            false,
            has_background,
            listener,
            cx,
        )
    }

    fn render_file_manager_context_menu_guarded_item(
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
        let theme = self.tokens.ui;
        let disabled = disabled
            || self.file_manager.read(cx).context_menu_presence.phase()
                == oxideterm_gpui_ui::motion::ExitPhase::Exiting;
        let color = if danger { theme.error } else { theme.text };
        let item =
            div()
                .h(px(FILE_MANAGER_CONTEXT_MENU_ITEM_HEIGHT))
                .w_full()
                .flex()
                .items_center()
                .gap(px(8.0))
                .px(px(self.tokens.metrics.ui_menu_item_padding_x))
                .py(px(5.0))
                .rounded(px(self.tokens.radii.md))
                .text_size(px(FILE_MANAGER_TEXT_XS))
                .text_color(rgb(color))
                .child(Self::render_lucide_icon(
                    icon,
                    FILE_MANAGER_ICON_SM,
                    if danger {
                        rgb(color)
                    } else {
                        rgba((color << 8) | 0xd9)
                    },
                ))
                .child(div().flex_1().min_w_0().truncate().child(
                    self.render_display_text_with_role(
                        SelectableTextRole::NonSelectable,
                        "file-manager-context-menu",
                        label.clone(),
                        label,
                        color,
                        cx,
                    ),
                ));
        let hover_bg = if danger {
            rgba((theme.error << 8) | 0x1f)
        } else {
            file_manager_hover_bg(theme.bg_hover, has_background)
        };
        // File manager uses conditional rendering for most unavailable items,
        // but long-running local operations should leave visible menu rows inert
        // like disabled browser/Radix menu items.
        // The shared workspace menu helper owns cx.listener wrapping, so callers
        // pass plain WorkspaceApp closures and avoid nested same-entity updates.
        let listener_with_dismissal =
            move |this: &mut Self,
                  event: &MouseDownEvent,
                  window: &mut Window,
                  cx: &mut Context<Self>| {
                this.dismiss_file_manager_context_menu(cx);
                listener(this, event, window, cx);
            };
        self.workspace_context_menu_styled_action(
            item,
            disabled,
            loading,
            ContextMenuActionableStyle {
                hover_background: Some(hover_bg),
                hover_text_color: None,
            },
            |_| {},
            listener_with_dismissal,
            cx,
        )
        .into_any_element()
    }

    fn render_file_manager_separator(&self, _has_background: bool) -> AnyElement {
        context_menu_separator(&self.tokens).into_any_element()
    }

    pub fn render_file_manager_dialog(
        &self,
        window: &mut Window,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(dialog) = self.file_manager.read(cx).dialog.clone() else {
            return div().into_any_element();
        };
        if let FileManagerDialog::Preview { entry } = &dialog {
            return self.render_file_manager_preview_modal(
                entry.clone(),
                window,
                has_background,
                cx,
            );
        }
        if let FileManagerDialog::Properties { entry, details } = &dialog {
            return self.render_file_manager_properties_modal(
                entry.clone(),
                details.clone(),
                window,
                has_background,
                cx,
            );
        }
        let title = match &dialog {
            FileManagerDialog::Drives => self.i18n.t("fileManager.selectDrive"),
            FileManagerDialog::NewFolder => self.i18n.t("fileManager.newFolder"),
            FileManagerDialog::NewFile => self.i18n.t("fileManager.newFile"),
            FileManagerDialog::Rename { .. } => self.i18n.t("fileManager.rename"),
            FileManagerDialog::Delete { .. } => self.i18n.t("fileManager.confirmDelete"),
            FileManagerDialog::EditBookmark { .. } => self.i18n.t("fileManager.editBookmark"),
            FileManagerDialog::Properties { .. } => self.i18n.t("fileManager.propTitleGetInfo"),
            FileManagerDialog::Preview { .. } => {
                unreachable!("preview uses dedicated QuickLook modal")
            }
        };
        let body = match dialog {
            FileManagerDialog::Drives => self.render_file_manager_drives_dialog(has_background, cx),
            FileManagerDialog::NewFolder
            | FileManagerDialog::NewFile
            | FileManagerDialog::Rename { .. } => {
                self.render_file_manager_name_dialog(has_background, cx)
            }
            FileManagerDialog::EditBookmark {
                path, icon, color, ..
            } => self.render_file_manager_bookmark_dialog(path, icon, color, has_background, cx),
            FileManagerDialog::Delete { files } => {
                self.render_file_manager_delete_dialog(files.len(), has_background, cx)
            }
            FileManagerDialog::Properties { entry, details } => {
                self.render_file_manager_properties_dialog(entry, details, has_background, cx)
            }
            FileManagerDialog::Preview { .. } => {
                unreachable!("preview uses dedicated QuickLook modal")
            }
        };
        let width = FILE_MANAGER_DIALOG_WIDTH_SM;
        let modern = self.tokens.is_modern_shell();
        let shell_radius = if modern {
            self.tokens.radii.modern_modal()
        } else {
            self.tokens.radii.lg
        };
        let shell_border = if modern {
            oxideterm_gpui_ui::surface::modern_popover_border_color(&self.tokens)
        } else {
            rgba((self.tokens.ui.border << 8) | FILE_MANAGER_DIALOG_BORDER_ALPHA)
        };
        let card = material_surface(&self.tokens, div(), MaterialRole::Dialog)
            .w(px(width.min(f32::from(window.viewport_size().width) - 32.0)))
            .max_h(px(
                (f32::from(window.viewport_size().height) * 0.86).max(240.0)
            ))
            .flex()
            .flex_col()
            .rounded(px(shell_radius))
            .when(modern, |card| card.clip_rounded())
            // Tauri DialogContent clips all child paint to the rounded
            // shell. Keep the local file-manager modal on the same
            // contract so body/footer backgrounds cannot leak.
            .overflow_hidden()
            .border_1()
            .border_color(shell_border)
            // Tauri DialogContent keeps inside clicks from becoming
            // backdrop outside-click dismissals.
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
            .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                &self.tokens,
            ))
            .child(
                div()
                    .h(px(48.0))
                    .px(px(16.0))
                    .flex()
                    .items_center()
                    .border_b_1()
                    .border_color(file_manager_border(self.tokens.ui.border, has_background))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_size(px(FILE_MANAGER_TEXT_SM))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(self.render_display_text_with_role(
                                SelectableTextRole::PlainDocument,
                                "file-manager-dialog-title",
                                title.clone(),
                                title,
                                self.tokens.ui.text,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .size(px(28.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(self.tokens.radii.sm))
                            .cursor_pointer()
                            .hover({
                                let theme = self.tokens.ui;
                                move |button| button.bg(rgb(theme.bg_hover))
                            })
                            .child(Self::render_lucide_icon(
                                LucideIcon::X,
                                FILE_MANAGER_ICON_MD,
                                rgb(self.tokens.ui.text_muted),
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, _window, cx| {
                                    this.close_file_manager_dialog(cx);
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ),
                    ),
            )
            .child(body);
        staged_dialog_overlay(
            &self.tokens,
            "file-manager-dialog",
            TauriBackdropRole::Dialog,
            staged_overlay_root().on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.close_file_manager_dialog(cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            ),
            card,
            8.0,
            oxideterm_gpui_ui::motion::MotionDuration::Control,
            true,
        )
    }

    fn render_file_manager_preview_modal(
        &self,
        entry: LocalFileEntry,
        window: &mut Window,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let viewport = window.viewport_size();
        let viewport_width = f32::from(viewport.width);
        let viewport_height = f32::from(viewport.height);
        // Tauri QuickLook uses width/height min(90vw/vh, fixed cap), with 95vw/vh
        // min/max guards so very small windows still leave a little backdrop visible.
        let max_width = viewport_width * 0.95;
        let max_height = viewport_height * 0.95;
        let min_width = FILE_MANAGER_QUICKLOOK_MIN_WIDTH.min(max_width);
        let min_height = FILE_MANAGER_QUICKLOOK_MIN_HEIGHT.min(max_height);
        let width = (viewport_width * 0.9)
            .min(FILE_MANAGER_QUICKLOOK_WIDTH)
            .max(min_width)
            .min(max_width);
        let height = (viewport_height * 0.9)
            .min(FILE_MANAGER_QUICKLOOK_HEIGHT)
            .max(min_height)
            .min(max_height);
        let form_visible = self.file_manager.read(cx).dialog_presence.phase()
            == oxideterm_gpui_ui::motion::ExitPhase::Visible;
        staged_overlay_root()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.begin_file_manager_rich_dialog_exit(cx);
                    cx.stop_propagation();
                }),
            )
            .child(staged_overlay_scrim(
                &self.tokens,
                "file-manager-preview-scrim",
                TauriBackdropRole::QuickLook,
                form_visible,
            ))
            .child(oxideterm_gpui_ui::motion::form_transition(
                &self.tokens,
                "file-manager-preview-transition",
                {
                    let modern = self.tokens.is_modern_shell();
                    let shell_radius = if modern {
                        self.tokens.radii.modern_modal()
                    } else {
                        self.tokens.radii.lg
                    };
                    let shell_border = if modern {
                        oxideterm_gpui_ui::surface::modern_popover_border_color(&self.tokens)
                    } else {
                        rgba((self.tokens.ui.border << 8) | FILE_MANAGER_DIALOG_BORDER_ALPHA)
                    };
                    div()
                        .w(px(width))
                        .h(px(height))
                        .flex()
                        .flex_col()
                        .rounded(px(shell_radius))
                        .when(modern, |dialog| dialog.clip_rounded())
                        .overflow_hidden()
                        // Tauri QuickLook is a single rounded border-box, but GPUI's
                        // overflow mask is rectangular. Keep this outer shell
                        // background-free so edge children own the visible color at
                        // every corner instead of exposing a second alpha layer.
                        .border_1()
                        .border_color(shell_border)
                        .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                            &self.tokens,
                        ))
                        .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                            cx.stop_propagation();
                        })
                        .child(self.render_file_manager_preview_dialog(
                            entry,
                            rounded_shell_child_radius(shell_radius),
                            has_background,
                            window,
                            cx,
                        ))
                },
                form_visible,
            ))
            .when(!form_visible, |backdrop| {
                backdrop.child(file_manager_dialog_exit_shield())
            })
            .into_any_element()
    }

    fn render_file_manager_properties_modal(
        &self,
        entry: LocalFileEntry,
        details: oxideterm_local_files::LocalFileProperties,
        window: &mut Window,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let width =
            FILE_MANAGER_DIALOG_WIDTH_SM.min(f32::from(window.viewport_size().width) - 32.0);
        let icon = file_icon_for_entry(&entry);
        let form_visible = self.file_manager.read(cx).dialog_presence.phase()
            == oxideterm_gpui_ui::motion::ExitPhase::Visible;
        staged_overlay_root()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.begin_file_manager_rich_dialog_exit(cx);
                    cx.stop_propagation();
                }),
            )
            .child(staged_overlay_scrim(
                &self.tokens,
                "file-manager-properties-scrim",
                TauriBackdropRole::Dialog,
                form_visible,
            ))
            .child(oxideterm_gpui_ui::motion::form_transition(
                &self.tokens,
                "file-manager-properties-transition",
                {
                    let modern = self.tokens.is_modern_shell();
                    let shell_radius = if modern {
                        self.tokens.radii.modern_modal()
                    } else {
                        self.tokens.radii.lg
                    };
                    let shell_border = if modern {
                        oxideterm_gpui_ui::surface::modern_popover_border_color(&self.tokens)
                    } else {
                        rgba((theme.border << 8) | FILE_MANAGER_DIALOG_BORDER_ALPHA)
                    };
                    material_surface(&self.tokens, div(), MaterialRole::Dialog)
                        .w(px(width.max(280.0)))
                        .max_h(px(
                            (f32::from(window.viewport_size().height) * 0.86).max(240.0)
                        ))
                        .flex()
                        .flex_col()
                        .rounded(px(shell_radius))
                        .when(modern, |dialog| dialog.clip_rounded())
                        // Tauri property dialogs inherit DialogContent
                        // overflow-hidden; GPUI needs the same explicit clipping
                        // plus footer corner ownership below.
                        .overflow_hidden()
                        .border_1()
                        .border_color(shell_border)
                        // Mirrors browser DialogContent bubbling: property fields
                        // stay interactive while the backdrop remains dismissible.
                        .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                            cx.stop_propagation();
                        })
                        .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                            &self.tokens,
                        ))
                }
                .child(
                    div()
                        .px(px(16.0))
                        .py(px(12.0))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .border_b_1()
                        .border_color(file_manager_border(theme.border, has_background))
                        .child(icon.render(FILE_MANAGER_ICON_MD, &self.tokens))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .truncate()
                                .text_size(px(FILE_MANAGER_TEXT_SM))
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.text))
                                .child(self.render_selectable_display_text(
                                    "file-manager-dialog-title",
                                    entry.path.as_str(),
                                    entry.name.clone(),
                                    theme.text,
                                    cx,
                                )),
                        )
                        .child(self.workspace_icon_action_button(
                            LucideIcon::X,
                            FILE_MANAGER_ICON_MD,
                            rgb(theme.text_muted),
                            IconButtonOptions {
                                hover_background: Some(rgb(theme.bg_hover)),
                                // Properties dialog close is an icon-only shadcn button in Tauri.
                                // Route it through the shared primitive so disabled/focus behavior
                                // stays consistent with other modal actions.
                                ..IconButtonOptions::opaque_toolbar(28.0, ButtonRadius::Sm)
                            },
                            |this, _event, _window, cx| {
                                this.begin_file_manager_rich_dialog_exit(cx);
                                cx.stop_propagation();
                            },
                            cx,
                        )),
                )
                .child(self.render_file_manager_properties_dialog(
                    entry,
                    details,
                    has_background,
                    cx,
                ))
                .child(
                    div()
                        .px(px(16.0))
                        .py(px(10.0))
                        .border_t_1()
                        .border_color(file_manager_border(theme.border, has_background))
                        .bg(file_manager_panel_bg(theme.bg_panel, has_background, 0xff))
                        .when(!self.tokens.is_modern_shell(), |footer| {
                            footer.rounded_b(px(rounded_shell_child_radius(self.tokens.radii.lg)))
                        })
                        .flex()
                        .justify_end()
                        .child(self.workspace_toolbar_action_button(
                            self.i18n.t("modals.host_key.actions.ok"),
                            None,
                            ToolbarButtonOptions {
                                background: Some(file_manager_hover_bg(
                                    theme.bg_hover,
                                    has_background,
                                )),
                                text_color: Some(rgb(theme.text)),
                                hover_background: Some(rgb(theme.bg_active)),
                                // The OK footer action is a button boundary, not selectable text.
                                ..ToolbarButtonOptions::compact_text(
                                    ButtonVariant::Secondary,
                                    ButtonRadius::Sm,
                                    28.0,
                                    12.0,
                                    FILE_MANAGER_TEXT_XS,
                                )
                            },
                            cx.listener(|this, _event, _window, cx| {
                                this.begin_file_manager_rich_dialog_exit(cx);
                                cx.stop_propagation();
                            }),
                        )),
                ),
                form_visible,
            ))
            .when(!form_visible, |backdrop| {
                backdrop.child(file_manager_dialog_exit_shield())
            })
            .into_any_element()
    }

    fn render_file_manager_name_dialog(
        &self,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target = FileManagerInput::DialogValue;
        let (dialog, dialog_value, focused) = {
            let file_manager = self.file_manager.read(cx);
            (
                file_manager.dialog.clone(),
                file_manager.dialog_value.clone(),
                file_manager.focused_input == Some(FileManagerInput::DialogValue),
            )
        };
        let placeholder = match dialog {
            Some(FileManagerDialog::NewFolder) => self.i18n.t("fileManager.folderName"),
            Some(FileManagerDialog::NewFile) => self.i18n.t("fileManager.fileName"),
            Some(FileManagerDialog::EditBookmark { .. }) => self.i18n.t("fileManager.bookmarkName"),
            _ => self.i18n.t("fileManager.newName"),
        };
        div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                self.text_input_with_workspace_ime(
                    target,
                    self.workspace_text_input(
                        target,
                        TextInputView {
                            value: &dialog_value,
                            placeholder,
                            focused,
                            caret_visible: self.caret_visible,
                            secret: false,
                            selected_all: false,
                            selected_range: self.ime_selected_range_for_target(target, cx),
                            marked_text: self.marked_text_for_target(target, cx),
                        },
                        cx,
                    )
                    .when(!self.tokens.is_modern_shell(), |el| {
                        el.bg(file_manager_bg(self.tokens.ui.bg_sunken, has_background))
                    }),
                    |this, cx| {
                        this.file_manager.update(cx, |file_manager, cx| {
                            file_manager.focused_input = Some(FileManagerInput::DialogValue);
                            file_manager.focused_dialog_footer_action = None;
                            cx.notify();
                        });
                    },
                    cx,
                ),
            )
            .child(self.render_file_manager_dialog_buttons(false, cx))
            .into_any_element()
    }

    fn render_file_manager_bookmark_dialog(
        &self,
        path: String,
        icon: Option<String>,
        color: Option<String>,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let target = FileManagerInput::DialogValue;
        let (dialog_value, focused) = {
            let file_manager = self.file_manager.read(cx);
            (
                file_manager.dialog_value.clone(),
                file_manager.focused_input == Some(FileManagerInput::DialogValue),
            )
        };
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let chip_radius = if modern {
            self.tokens.radii.md
        } else {
            self.tokens.radii.sm
        };
        let selected_icon = icon.as_deref().unwrap_or("folder");
        let parsed_color = color.as_deref().and_then(parse_bookmark_color);
        let resolved_color = parsed_color.unwrap_or(theme.accent);
        let hover_bg = file_manager_hover_bg(theme.bg_hover, has_background);
        let icon_grid =
            div()
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .children(BOOKMARK_ICON_OPTIONS.iter().map(|&(icon_id, lucide)| {
                    let active = selected_icon == icon_id;
                    let border_color = if active {
                        rgb(resolved_color)
                    } else {
                        file_manager_border(theme.border, has_background)
                    };
                    let fill = if active {
                        rgba((resolved_color << 8) | if theme.is_light() { 0x1a } else { 0x24 })
                    } else {
                        file_manager_bg(theme.bg_sunken, has_background)
                    };
                    div()
                        .id(SharedString::from(format!(
                            "file-manager-bookmark-icon-{icon_id}"
                        )))
                        .size(px(30.0))
                        .rounded(px(chip_radius))
                        .border_1()
                        .border_color(border_color)
                        .bg(fill)
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .when(!active, |chip| chip.hover(move |s| s.bg(hover_bg)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.file_manager.update(cx, |file_manager, cx| {
                                    if let Some(FileManagerDialog::EditBookmark { icon, .. }) =
                                        file_manager.dialog.as_mut()
                                    {
                                        *icon = (icon_id != "folder").then(|| icon_id.to_string());
                                        cx.notify();
                                    }
                                });
                                cx.stop_propagation();
                            }),
                        )
                        .child(Self::render_lucide_icon(
                            lucide,
                            14.0,
                            rgb(if active {
                                resolved_color
                            } else {
                                theme.text_muted
                            }),
                        ))
                }));

        let picker_view = cx.weak_entity();
        let color_row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(8.0))
            .child(oxideterm_gpui_ui::color_picker_swatch(
                "file-manager-bookmark-color-picker",
                &self.tokens,
                resolved_color,
                28.0,
                chip_radius,
                move |hex, _window, cx| {
                    let _ = picker_view.update(cx, |this, cx| {
                        this.file_manager.update(cx, |file_manager, cx| {
                            if let Some(FileManagerDialog::EditBookmark { color, .. }) =
                                file_manager.dialog.as_mut()
                            {
                                *color = Some(hex);
                                cx.notify();
                            }
                        });
                    });
                },
            ))
            .child(
                div()
                    .px(px(6.0))
                    .py(px(3.0))
                    .rounded(px(self.tokens.radii.sm))
                    .bg(file_manager_bg(theme.bg_sunken, has_background))
                    .font_family(self.mono_font_family.clone())
                    .text_size(px(11.0))
                    .text_color(rgb(theme.text_secondary))
                    .child(oxideterm_gpui_ui::format_rgb24_hex(resolved_color)),
            )
            .children(BOOKMARK_COLOR_PRESETS.iter().map(|&preset| {
                let active = parsed_color == Some(preset);
                let hex = oxideterm_gpui_ui::format_rgb24_hex(preset);
                div()
                    .id(SharedString::from(format!(
                        "file-manager-bookmark-color-{preset:06x}"
                    )))
                    .size(px(20.0))
                    .rounded_full()
                    .border_2()
                    .border_color(if active {
                        rgb(theme.text)
                    } else {
                        rgba(0x00000000)
                    })
                    .bg(rgb(preset))
                    .cursor_pointer()
                    .hover(move |s| s.border_color(rgb(theme.text_muted)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            let hex = hex.clone();
                            this.file_manager.update(cx, |file_manager, cx| {
                                if let Some(FileManagerDialog::EditBookmark { color, .. }) =
                                    file_manager.dialog.as_mut()
                                {
                                    *color = Some(hex);
                                    cx.notify();
                                }
                            });
                            cx.stop_propagation();
                        }),
                    )
            }))
            .when(parsed_color.is_some(), |row| {
                row.child(self.workspace_toolbar_action_button(
                    self.i18n.t("fileManager.bookmarkColorReset"),
                    None,
                    ToolbarButtonOptions {
                        background: Some(file_manager_bg(theme.bg_sunken, has_background)),
                        text_color: Some(rgb(theme.text_muted)),
                        hover_background: Some(hover_bg),
                        ..ToolbarButtonOptions::compact_text(
                            ButtonVariant::Secondary,
                            ButtonRadius::Sm,
                            24.0,
                            8.0,
                            FILE_MANAGER_TEXT_XS,
                        )
                    },
                    cx.listener(|this, _, _, cx| {
                        this.file_manager.update(cx, |file_manager, cx| {
                            if let Some(FileManagerDialog::EditBookmark { color, .. }) =
                                file_manager.dialog.as_mut()
                            {
                                *color = None;
                                cx.notify();
                            }
                        });
                        cx.stop_propagation();
                    }),
                ))
            });

        div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(
                self.text_input_with_workspace_ime(
                    target,
                    self.workspace_text_input(
                        target,
                        TextInputView {
                            value: &dialog_value,
                            placeholder: self.i18n.t("fileManager.bookmarkName"),
                            focused,
                            caret_visible: self.caret_visible,
                            secret: false,
                            selected_all: false,
                            selected_range: self.ime_selected_range_for_target(target, cx),
                            marked_text: self.marked_text_for_target(target, cx),
                        },
                        cx,
                    )
                    .when(!modern, |el| {
                        el.bg(file_manager_bg(theme.bg_sunken, has_background))
                    }),
                    |this, cx| {
                        this.file_manager.update(cx, |file_manager, cx| {
                            file_manager.focused_input = Some(FileManagerInput::DialogValue);
                            cx.notify();
                        });
                    },
                    cx,
                ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(FILE_MANAGER_TEXT_XS))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("fileManager.bookmarkIcon")),
                    )
                    .child(icon_grid),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(
                        div()
                            .text_size(px(FILE_MANAGER_TEXT_XS))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("fileManager.bookmarkColor")),
                    )
                    .child(color_row),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .text_size(px(FILE_MANAGER_TEXT_XS))
                    .child(div().text_color(rgb(theme.text_muted)).child(
                        self.render_display_text_with_role(
                            SelectableTextRole::PlainDocument,
                            "file-manager-bookmark-dialog",
                            "path-label",
                            self.i18n.t("fileManager.bookmarkPath"),
                            theme.text_muted,
                            cx,
                        ),
                    ))
                    .child(
                        div()
                            .px(px(8.0))
                            .py(px(6.0))
                            .rounded(px(self.tokens.radii.sm))
                            .bg(file_manager_bg(theme.bg_sunken, has_background))
                            .font_family(self.mono_font_family.clone())
                            .truncate()
                            .child(self.render_selectable_display_text(
                                "file-manager-bookmark-path",
                                "edit-bookmark",
                                path,
                                theme.text,
                                cx,
                            )),
                    ),
            )
            .child(self.render_file_manager_dialog_buttons(false, cx))
            .into_any_element()
    }

    fn render_file_manager_delete_dialog(
        &self,
        count: usize,
        _has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .p(px(16.0))
            .flex()
            .flex_col()
            .gap(px(12.0))
            .text_size(px(FILE_MANAGER_TEXT_SM))
            .child(
                self.i18n
                    .t_count("fileManager.confirmDeleteDesc", count as u64),
            )
            .child(self.render_file_manager_dialog_buttons(true, cx))
            .into_any_element()
    }

    fn render_file_manager_dialog_buttons(
        &self,
        danger: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let primary_disabled = self.file_manager_dialog_primary_disabled(cx);
        let focused_action = self.file_manager.read(cx).focused_dialog_footer_action;
        div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(
                // Tauri LocalFileManager uses DialogFooter + shadcn Button
                // for create/rename/delete prompts. Keep native prompt
                // buttons on the same shared button primitive as other modal
                // footers instead of hand-drawing div chrome here.
                self.workspace_confirm_footer_action_button(
                    self.i18n.t("common.actions.cancel"),
                    ButtonVariant::Ghost,
                    ConfirmDialogAction::Cancel,
                    false,
                    focused_action,
                    |this, _event, _window, cx| {
                        this.close_file_manager_dialog(cx);
                        cx.stop_propagation();
                        cx.notify();
                    },
                    cx,
                ),
            )
            .child(self.workspace_confirm_footer_action_button(
                if danger {
                    self.i18n.t("fileManager.delete")
                } else {
                    match self.file_manager.read(cx).dialog {
                        Some(FileManagerDialog::Rename { .. }) => self.i18n.t("fileManager.rename"),
                        Some(FileManagerDialog::EditBookmark { .. }) => {
                            self.i18n.t("sftp.preview.save")
                        }
                        _ => self.i18n.t("common.actions.confirm"),
                    }
                },
                if danger {
                    ButtonVariant::Destructive
                } else {
                    ButtonVariant::Default
                },
                ConfirmDialogAction::Confirm,
                primary_disabled,
                focused_action,
                |this, _event, _window, cx| {
                    this.accept_file_manager_dialog(cx);
                    cx.stop_propagation();
                },
                cx,
            ))
            .into_any_element()
    }

    fn render_file_manager_drives_dialog(
        &self,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let border = oxideterm_gpui_ui::surface::control_border_color(&self.tokens);
        let seam = oxideterm_gpui_ui::chrome_seam_color(&self.tokens, false);
        let hover_bg = oxideterm_gpui_ui::surface::control_soft_hover_color(&self.tokens);
        let card_bg = file_manager_bg(theme.bg_card, has_background);
        let track_bg = rgba((theme.border << 8) | 0x66);
        let (drives, current_path) = {
            let state = self.file_manager.read(cx);
            (state.drives.clone(), state.path.clone())
        };
        let active_drive_path = drives
            .iter()
            .filter(|drive| {
                current_path == drive.path
                    || current_path.starts_with(drive.path.as_str())
                        && (drive.path.ends_with('/')
                            || drive.path.ends_with('\\')
                            || current_path
                                .as_bytes()
                                .get(drive.path.len())
                                .is_some_and(|b| matches!(*b, b'/' | b'\\')))
            })
            .max_by_key(|drive| drive.path.len())
            .map(|drive| drive.path.clone());

        let mut group = div()
            .w_full()
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(border)
            .bg(card_bg)
            .overflow_hidden()
            .flex()
            .flex_col();

        for (index, drive) in drives.iter().enumerate() {
            if index > 0 {
                group = group.child(div().w_full().h(px(1.0)).bg(seam));
            }
            let is_active = active_drive_path.as_deref() == Some(drive.path.as_str());
            let used_ratio = if drive.total_space > 0 {
                let used = drive.total_space.saturating_sub(drive.available_space);
                (used as f64 / drive.total_space as f64).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };
            let bar_color = if used_ratio >= 0.92 {
                rgb(theme.error)
            } else if used_ratio >= 0.80 {
                rgb(theme.warning)
            } else {
                rgb(theme.accent)
            };
            let icon = if drive.drive_type == "network" {
                LucideIcon::Network
            } else {
                LucideIcon::HardDrive
            };
            let capacity = if drive.total_space > 0 {
                format!(
                    "{} {} / {}",
                    self.i18n.t("fileManager.available"),
                    format_file_size(drive.available_space),
                    format_file_size(drive.total_space),
                )
            } else {
                String::new()
            };

            let mut meta = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(self.tokens.metrics.ui_text_sm))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(rgb(theme.text_heading))
                                        .child(drive.name.clone()),
                                )
                                .when(drive.read_only, |row| {
                                    row.child(oxideterm_gpui_ui::status_pill(
                                        &self.tokens,
                                        self.i18n.t("fileManager.readOnly"),
                                        oxideterm_gpui_ui::StatusPillOptions::new(
                                            oxideterm_gpui_ui::StatusTone::Warning,
                                        )
                                        .compact(),
                                    ))
                                }),
                        )
                        .when(!capacity.is_empty(), |row| {
                            row.child(
                                div()
                                    .flex_none()
                                    .text_size(px(FILE_MANAGER_TEXT_XS))
                                    .text_color(rgb(theme.text_muted))
                                    .font_features(
                                        oxideterm_gpui_ui::typography::tabular_nums_features(),
                                    )
                                    .child(capacity),
                            )
                        }),
                )
                .child(
                    div()
                        .w_full()
                        .min_w_0()
                        .truncate()
                        .text_size(px(FILE_MANAGER_TEXT_XS))
                        .text_color(rgb(theme.text_muted))
                        .child(drive.path.clone()),
                );

            if drive.total_space > 0 {
                meta = meta.child(
                    div()
                        .w_full()
                        .h(px(3.0))
                        .mt(px(2.0))
                        .rounded_full()
                        .bg(track_bg)
                        .overflow_hidden()
                        .child(
                            div()
                                .h_full()
                                .w(gpui::relative(used_ratio))
                                .rounded_full()
                                .bg(bar_color),
                        ),
                );
            }

            group = group.child(
                div()
                    .w_full()
                    .px(px(12.0))
                    .py(px(10.0))
                    .flex()
                    .items_center()
                    .gap(px(11.0))
                    .hover(move |row| row.bg(hover_bg))
                    .cursor_pointer()
                    .child(
                        div()
                            .size(px(32.0))
                            .flex_none()
                            .rounded(px(self.tokens.radii.sm))
                            .bg(if is_active {
                                rgba((theme.accent << 8) | 0x1e)
                            } else {
                                rgba((theme.bg_hover << 8) | 0xb3)
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Self::render_lucide_icon(
                                icon,
                                15.0,
                                rgb(if is_active {
                                    theme.accent
                                } else {
                                    theme.text_secondary
                                }),
                            )),
                    )
                    .child(meta)
                    .child(
                        div()
                            .flex_none()
                            .opacity(if is_active { 1.0 } else { 0.4 })
                            .child(Self::render_lucide_icon(
                                if is_active {
                                    LucideIcon::Check
                                } else {
                                    LucideIcon::ChevronRight
                                },
                                13.0,
                                rgb(if is_active {
                                    theme.accent
                                } else {
                                    theme.text_muted
                                }),
                            )),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener({
                            let path = drive.path.clone();
                            move |this, _event, _window, cx| {
                                this.set_file_manager_path(path.clone(), cx);
                                this.close_file_manager_dialog(cx);
                                cx.stop_propagation();
                                cx.notify();
                            }
                        }),
                    ),
            );
        }

        div()
            .w_full()
            .px(px(14.0))
            .py(px(12.0))
            .child(group)
            .into_any_element()
    }
}
