use super::*;

impl SftpDialogView {
    pub(super) fn render_sftp_drives_dialog_body(
        &self,
        drives: Result<Vec<oxideterm_local_files::LocalDrive>, String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let drives = match drives {
            Ok(drives) => drives,
            Err(error) => return div().child(error).into_any_element(),
        };
        let drive_count = drives.len();
        div()
            .px(px(16.0))
            .py(px(12.0))
            .child(
                div()
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgb(theme.border))
                    .overflow_hidden()
                    .children(drives.into_iter().enumerate().map(|(index, drive)| {
                        let path = drive.path.clone();
                        let is_first = index == 0;
                        let is_last = index + 1 == drive_count;
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .px(px(12.0))
                            .py(px(10.0))
                            .border_b_1()
                            .border_color(rgba((theme.border << 8) | SFTP_DIALOG_BORDER_HALF_ALPHA))
                            // Browser overflow clips the first and last painted
                            // rows into the rounded drive list; GPUI needs the
                            // edge rows to own those corners explicitly.
                            .when(is_first, |row| {
                                row.rounded_t(px(rounded_shell_child_radius(self.tokens.radii.md)))
                            })
                            .when(is_last, |row| {
                                row.rounded_b(px(rounded_shell_child_radius(self.tokens.radii.md)))
                            })
                            .bg(rgb(theme.bg_panel))
                            .hover(move |row| row.bg(rgb(theme.bg_hover)))
                            .cursor_pointer()
                            .child(render_lucide_icon(
                                if drive.drive_type == "network" {
                                    LucideIcon::Network
                                } else {
                                    LucideIcon::HardDrive
                                },
                                16.0,
                                rgb(theme.text_muted),
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(6.0))
                                            .text_size(px(ui.text_sm))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(theme.text))
                                            .child(drive.name)
                                            .when(drive.read_only, |row| {
                                                row.child(
                                                    div()
                                                        .rounded(px(self.tokens.radii.xs))
                                                        .px(px(4.0))
                                                        .py(px(2.0))
                                                        .text_size(px(ui.text_small))
                                                        .bg(rgba(
                                                            (theme.warning << 8)
                                                                | SFTP_READONLY_BADGE_BG_ALPHA,
                                                        ))
                                                        .text_color(rgb(theme.warning))
                                                        .child(
                                                            self.i18n.t("sftp.dialogs.readOnly"),
                                                        ),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .mt(px(2.0))
                                            .text_size(px(ui.text_xs))
                                            .text_color(rgb(theme.text_muted))
                                            .child(path.clone()),
                                    )
                                    .child(
                                        div()
                                            .mt(px(2.0))
                                            .text_size(px(ui.text_small))
                                            .text_color(rgb(theme.text_muted))
                                            .child(format!(
                                                "{} {} / {}",
                                                format_file_size(drive.available_space),
                                                self.i18n.t("sftp.dialogs.available"),
                                                format_file_size(drive.total_space),
                                            )),
                                    ),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _event, _window, cx| {
                                    this.sftp_view().update(cx, |sftp_view, cx| {
                                        sftp_view.open_picked_local_folder(
                                            path.clone(),
                                            BrowseAudit::capture(),
                                            cx,
                                        );
                                    });
                                    this.send(SftpDialogRequest::Close, _window, cx);
                                    cx.stop_propagation();
                                }),
                            )
                    })),
            )
            .into_any_element()
    }

    pub(super) fn render_sftp_delete_dialog_body(
        &self,
        files: Vec<String>,
        _has_background: bool,
        cx: &App,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let list_radius = if modern {
            self.tokens.radii.modern_scaled(10.0, 12.0)
        } else {
            self.tokens.radii.sm
        };
        div()
            .px(px(if modern { 20.0 } else { 16.0 }))
            .py(px(if modern { 10.0 } else { 12.0 }))
            .child(
                div()
                    .id("sftp-drives-scroll")
                    .max_h(px(144.0))
                    .selectable_overflow_y_scroll(&self.sftp_view().read(cx).drives_scroll)
                    .rounded(px(list_radius))
                    .border_1()
                    .border_color(if modern {
                        oxideterm_gpui_ui::control_border_color(&self.tokens)
                    } else {
                        rgba((theme.border << 8) | SFTP_DIALOG_BORDER_HALF_ALPHA)
                    })
                    .bg(if modern {
                        oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
                    } else {
                        rgb(theme.bg_sunken)
                    })
                    .px(px(10.0))
                    .py(px(8.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .children(files.into_iter().map(|file| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .min_w(px(0.0))
                            .child(render_lucide_icon(
                                LucideIcon::File,
                                ui.size(13.0),
                                rgb(theme.text_muted),
                            ))
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .font_family(self.mono_font.clone())
                                    .text_size(px(ui.text_xs))
                                    .text_color(rgb(theme.text))
                                    .child(file),
                            )
                    })),
            )
            .into_any_element()
    }

    pub(super) fn render_sftp_dialog_input(
        &self,
        placeholder_key: &'static str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let (focused, dialog_value) = {
            let sftp_view = self.sftp_view().read(cx);
            (
                sftp_view.focused_input == Some(SftpInput::DialogValue),
                sftp_view.dialog_value.clone(),
            )
        };
        let modern = self.tokens.is_modern_shell();
        div()
            .px(px(if modern { 20.0 } else { 16.0 }))
            .py(px(if modern { 10.0 } else { 12.0 }))
            .child(
                div()
                    .h(px(ui.size(36.0)))
                    .w_full()
                    .rounded(px(if modern {
                        self.tokens.radii.modern_scaled(10.0, 12.0)
                    } else {
                        self.tokens.radii.md
                    }))
                    .border_1()
                    .border_color(if focused {
                        rgb(theme.accent)
                    } else if modern {
                        oxideterm_gpui_ui::control_border_color(&self.tokens)
                    } else {
                        rgb(theme.border)
                    })
                    .bg(if modern {
                        oxideterm_gpui_ui::control_field_fill_color(&self.tokens)
                    } else {
                        rgb(theme.bg)
                    })
                    .px(px(12.0))
                    .flex()
                    .items_center()
                    .child(self.render_sftp_inline_text(
                        SftpInput::DialogValue,
                        None,
                        &dialog_value,
                        placeholder_key,
                        focused,
                        cx,
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, cx| {
                            this.sftp_view().update(cx, |sftp_view, cx| {
                                if sftp_view.set_input_focus(Some(SftpInput::DialogValue), cx) {
                                    cx.notify();
                                }
                            });
                            cx.stop_propagation();
                        }),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_sftp_bookmark_edit_body(
        &self,
        duplicate_notice: bool,
        missing_local_notice: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let (focused_input, name, local_path, remote_path, sync_browsing) = {
            let sftp_view = self.sftp_view().read(cx);
            (
                sftp_view.focused_input,
                sftp_view.dialog_value.clone(),
                sftp_view.dialog_bookmark_local_path.clone(),
                sftp_view.dialog_bookmark_remote_path.clone(),
                sftp_view.dialog_bookmark_sync_browsing,
            )
        };

        let mut body = div()
            .px(px(16.0))
            .py(px(12.0))
            .flex()
            .flex_col()
            .gap(px(10.0));

        if duplicate_notice {
            body = body.child(
                div()
                    .w_full()
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgba((theme.info << 8) | 0x4d))
                    .bg(rgba((theme.info << 8) | 0x14))
                    .px(px(10.0))
                    .py(px(7.0))
                    .text_size(px(ui.text_xs))
                    .text_color(rgb(theme.text))
                    .child(self.i18n.t("sftp.bookmarks.duplicate_found_hint")),
            );
        }

        if missing_local_notice {
            body = body.child(
                div()
                    .w_full()
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgba((theme.warning << 8) | 0x55))
                    .bg(rgba((theme.warning << 8) | 0x14))
                    .px(px(10.0))
                    .py(px(7.0))
                    .text_size(px(ui.text_xs))
                    .text_color(rgb(theme.text))
                    .child(self.i18n.t("sftp.bookmarks.local_missing_hint")),
            );
        }

        let field = |label_key: &'static str,
                     input: SftpInput,
                     value: String,
                     placeholder_key: &'static str,
                     cx: &mut Context<Self>| {
            let focused = focused_input == Some(input);
            div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(ui.text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(self.i18n.t(label_key)),
                )
                .child(
                    div()
                        .h(px(ui.size(34.0)))
                        .w_full()
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(if focused {
                            rgb(theme.accent)
                        } else {
                            rgb(theme.border)
                        })
                        .bg(rgb(theme.bg))
                        .px(px(10.0))
                        .flex()
                        .items_center()
                        .child(self.render_sftp_inline_text(
                            input,
                            None,
                            &value,
                            placeholder_key,
                            focused,
                            cx,
                        ))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _event, _window, cx| {
                                this.sftp_view().update(cx, |sftp_view, cx| {
                                    if sftp_view.set_input_focus(Some(input), cx) {
                                        cx.notify();
                                    }
                                });
                                cx.stop_propagation();
                            }),
                        ),
                )
        };

        body = body
            .child(field(
                "sftp.bookmarks.name_label",
                SftpInput::DialogValue,
                name,
                "sftp.dialogs.rename_bookmark_desc",
                cx,
            ))
            .child(field(
                "sftp.bookmarks.local_path_label",
                SftpInput::BookmarkLocalPath,
                local_path,
                "sftp.bookmarks.local_path_placeholder",
                cx,
            ))
            .child(field(
                "sftp.bookmarks.remote_path_label",
                SftpInput::BookmarkRemotePath,
                remote_path,
                "sftp.bookmarks.remote_path_placeholder",
                cx,
            ))
            .child(
                div()
                    .mt(px(2.0))
                    .flex()
                    .items_center()
                    .justify_between()
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgba((theme.border << 8) | 0x66))
                    .px(px(10.0))
                    .py(px(8.0))
                    .cursor_pointer()
                    .hover(|row| row.bg(rgb(theme.bg_hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, cx| {
                            this.sftp_view().update(cx, |sftp_view, cx| {
                                sftp_view.dialog_bookmark_sync_browsing =
                                    !sftp_view.dialog_bookmark_sync_browsing;
                                cx.notify();
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .text_size(px(ui.text_xs))
                            .text_color(rgb(theme.text))
                            .child(render_lucide_icon(
                                LucideIcon::Link2,
                                ui.size(SFTP_ICON_SM),
                                rgb(if sync_browsing {
                                    theme.accent
                                } else {
                                    theme.text_muted
                                }),
                            ))
                            .child(self.i18n.t("sftp.bookmarks.sync_browsing_toggle")),
                    )
                    .child(
                        div()
                            .text_size(px(ui.text_xs))
                            .text_color(rgb(if sync_browsing {
                                theme.accent
                            } else {
                                theme.text_muted
                            }))
                            .child(self.i18n.t(if sync_browsing {
                                "sftp.bookmarks.sync_on_hint"
                            } else {
                                "sftp.bookmarks.sync_off_hint"
                            })),
                    ),
            );

        body.into_any_element()
    }
}
