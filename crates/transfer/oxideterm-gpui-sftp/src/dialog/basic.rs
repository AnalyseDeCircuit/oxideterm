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
        let border = oxideterm_gpui_ui::surface::control_border_color(&self.tokens);
        let seam = oxideterm_gpui_ui::chrome_seam_color(&self.tokens, false);
        let hover_bg = oxideterm_gpui_ui::surface::control_soft_hover_color(&self.tokens);
        let track_bg = rgba((theme.border << 8) | 0x66);
        let mut group = div()
            .w_full()
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(border)
            .bg(rgb(theme.bg_card))
            .overflow_hidden()
            .flex()
            .flex_col();

        for (index, drive) in drives.into_iter().enumerate() {
            if index > 0 {
                group = group.child(div().w_full().h(px(1.0)).bg(seam));
            }
            let path = drive.path.clone();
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
            let capacity = if drive.total_space > 0 {
                format!(
                    "{} {} / {}",
                    format_file_size(drive.available_space),
                    self.i18n.t("sftp.dialogs.available"),
                    format_file_size(drive.total_space),
                )
            } else {
                String::new()
            };

            let mut meta = div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .child(
                            div()
                                .min_w(px(0.0))
                                .flex_1()
                                .flex()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .min_w(px(0.0))
                                        .truncate()
                                        .text_size(px(ui.text_sm))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .text_color(rgb(theme.text_heading))
                                        .child(drive.name),
                                )
                                .when(drive.read_only, |row| {
                                    row.child(oxideterm_gpui_ui::status_pill(
                                        &self.tokens,
                                        self.i18n.t("sftp.dialogs.readOnly"),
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
                                    .text_size(px(ui.text_small))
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
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(ui.text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(path.clone()),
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
                    .flex()
                    .items_center()
                    .gap(px(11.0))
                    .px(px(12.0))
                    .py(px(10.0))
                    .hover(move |row| row.bg(hover_bg))
                    .cursor_pointer()
                    .child(
                        div()
                            .size(px(32.0))
                            .flex_none()
                            .rounded(px(self.tokens.radii.sm))
                            .bg(rgba((theme.bg_hover << 8) | 0xb3))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(render_lucide_icon(
                                if drive.drive_type == "network" {
                                    LucideIcon::Network
                                } else {
                                    LucideIcon::HardDrive
                                },
                                15.0,
                                rgb(theme.text_muted),
                            )),
                    )
                    .child(meta)
                    .child(div().flex_none().opacity(0.4).child(render_lucide_icon(
                        LucideIcon::ChevronRight,
                        13.0,
                        rgb(theme.text_muted),
                    )))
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
                    ),
            );
        }

        div()
            .px(px(14.0))
            .py(px(12.0))
            .child(group)
            .into_any_element()
    }

    pub(super) fn render_sftp_delete_dialog_body(
        &self,
        files: Arc<Vec<String>>,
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
        use oxideterm_gpui_ui::virtual_list::{TauriVirtualListSpec, tauri_virtual_uniform_list};
        let scroll = self.sftp_view().read(cx).delete_scroll.clone();
        let font = self.mono_font.clone();
        let row_height = (ui.text_xs * 1.5).max(ui.size(13.0)) + 4.0;
        let height = (files.len() as f32 * row_height).min(144.0 - 8.0 - 4.0 - 2.0);
        div()
            .px(px(if modern { 20.0 } else { 16.0 }))
            .py(px(if modern { 10.0 } else { 12.0 }))
            .child(
                div()
                    .max_h(px(144.0))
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
                    .pt(px(8.0))
                    .pb(px(4.0))
                    .child(
                        tauri_virtual_uniform_list(
                            "sftp-delete-files",
                            files.len(),
                            scroll,
                            TauriVirtualListSpec::new(px(row_height), 4),
                            move |range, _, _| {
                                range
                                    .map(|index| {
                                        div()
                                            .h(px(row_height))
                                            .pb(px(4.0))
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
                                                    .font_family(font.clone())
                                                    .text_size(px(ui.text_xs))
                                                    .text_color(rgb(theme.text))
                                                    .child(files[index].clone()),
                                            )
                                    })
                                    .collect()
                            },
                        )
                        .h(px(height))
                        .on_scroll(|_, _, cx| cx.stop_propagation()),
                    ),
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
