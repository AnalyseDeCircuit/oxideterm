use super::*;

impl SftpDialogView {
    pub(super) fn render_sftp_dialog(
        &self,
        dialog: SftpDialog,
        has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let dialog_visible = self.sftp_view().read(cx).dialog_presence.phase()
            == oxideterm_gpui_ui::motion::ExitPhase::Visible;
        if let SftpDialog::EditorCloseConfirm { name } = dialog.clone() {
            return self.render_sftp_editor_close_confirm_dialog(name, cx);
        }

        let theme = self.tokens.ui;
        let (title, description, body, primary) = match dialog.clone() {
            SftpDialog::Drives(drives) => (
                self.i18n.t("sftp.dialogs.select_drive"),
                self.i18n.t("sftp.dialogs.select_drive_desc"),
                self.render_sftp_drives_dialog_body(drives, cx),
                None,
            ),
            SftpDialog::Rename { .. } => (
                self.i18n.t("sftp.dialogs.rename"),
                self.i18n.t("sftp.dialogs.rename_desc"),
                self.render_sftp_dialog_input("sftp.dialogs.rename_desc", cx),
                Some(self.i18n.t("sftp.dialogs.rename")),
            ),
            SftpDialog::BookmarkEdit {
                duplicate_notice,
                missing_local_notice,
                ..
            } => (
                self.i18n.t("sftp.dialogs.edit_bookmark"),
                self.i18n.t("sftp.dialogs.edit_bookmark_desc"),
                self.render_sftp_bookmark_edit_body(duplicate_notice, missing_local_notice, cx),
                Some(self.i18n.t("sftp.dialogs.save_bookmark")),
            ),
            SftpDialog::NewFolder { .. } => (
                self.i18n.t("sftp.dialogs.new_folder"),
                self.i18n.t("sftp.dialogs.new_folder_desc"),
                self.render_sftp_dialog_input("sftp.dialogs.new_folder_placeholder", cx),
                Some(self.i18n.t("sftp.dialogs.create")),
            ),
            SftpDialog::Delete { files, .. } => (
                self.i18n.t("sftp.dialogs.delete"),
                self.i18n
                    .t_count("sftp.dialogs.delete_confirm", files.len() as u64),
                self.render_sftp_delete_dialog_body(files, has_background, cx),
                Some(self.i18n.t("sftp.dialogs.delete")),
            ),
            SftpDialog::Permissions {
                targets,
                has_unknown_target,
                display_path,
                draft,
                special_expanded,
                octal_invalid,
                ..
            } => {
                let description = if targets.len() == 1 {
                    display_path
                } else {
                    self.i18n
                        .t_count("sftp.permissions.selected_items", targets.len() as u64)
                };
                (
                    self.i18n.t("sftp.permissions.title"),
                    description,
                    self.render_sftp_permissions_body(
                        draft,
                        special_expanded,
                        octal_invalid,
                        has_unknown_target,
                        cx,
                    ),
                    Some(self.i18n.t("sftp.permissions.apply")),
                )
            }
            SftpDialog::Elevate {
                host_title,
                saved_credentials,
                selected_credential,
                advanced_expanded,
                submitting,
                error,
                ..
            } => (
                self.i18n.t("sftp.elevation.title"),
                host_title,
                self.render_sftp_elevate_body(
                    &saved_credentials,
                    selected_credential,
                    advanced_expanded,
                    submitting,
                    error.as_ref(),
                    cx,
                ),
                Some(if submitting {
                    self.i18n.t("sftp.elevation.submitting")
                } else {
                    self.i18n.t("sftp.elevation.submit")
                }),
            ),
            SftpDialog::Conflict => (
                self.i18n.t("sftp.conflict.title"),
                self.sftp_conflict_description(),
                self.render_sftp_conflict_body(has_background, cx),
                Some(self.i18n.t("sftp.conflict.keep_both")),
            ),
            SftpDialog::Diff { view } => (
                self.i18n.t("sftp.diff.title"),
                self.i18n.t("sftp.diff.description"),
                self.render_sftp_diff_body(view, cx),
                Some(self.i18n.t("sftp.diff.close")),
            ),
            SftpDialog::Preview { name } => (
                name,
                self.i18n.t("sftp.preview.description"),
                self.render_sftp_preview_body(has_background, cx),
                Some(self.i18n.t("sftp.preview.close")),
            ),
            SftpDialog::Editor { name } => (
                name,
                String::new(),
                self.render_sftp_editor_body(has_background, cx),
                None,
            ),
            SftpDialog::EditorCloseConfirm { .. } => unreachable!(),
            SftpDialog::ExternalEditConflict {
                remote_path,
                local_path,
                ..
            } => (
                self.i18n.t("sftp.external_edit.conflict_title"),
                oxideterm_sftp::display_remote_path(&remote_path).into_owned(),
                div()
                    .px(px(16.0))
                    .py(px(14.0))
                    .flex()
                    .flex_col()
                    .gap(px(10.0))
                    .child(
                        div()
                            .text_size(px(ui.text_xs))
                            .text_color(rgb(theme.text))
                            .child(self.i18n.t("sftp.external_edit.conflict_desc")),
                    )
                    .child(
                        div()
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(self.tokens.radii.sm))
                            .bg(rgb(theme.bg_sunken))
                            .font_family(self.mono_font.clone())
                            .text_size(px(ui.text_xs))
                            .text_color(rgb(theme.text_muted))
                            .truncate()
                            .child(local_path),
                    )
                    .into_any_element(),
                None,
            ),
        };
        let width = match &dialog {
            SftpDialog::Drives(_) => SFTP_DIALOG_WIDTH_XS,
            SftpDialog::Rename { .. }
            | SftpDialog::NewFolder { .. }
            | SftpDialog::Delete { .. } => SFTP_DIALOG_WIDTH_SM,
            SftpDialog::Permissions { .. } => SFTP_DIALOG_WIDTH_PERMISSIONS,
            SftpDialog::Elevate { .. } | SftpDialog::ExternalEditConflict { .. } => {
                SFTP_DIALOG_WIDTH_ELEVATE
            }
            SftpDialog::BookmarkEdit { .. } | SftpDialog::Conflict => SFTP_DIALOG_WIDTH_LG,
            SftpDialog::Diff { .. } => SFTP_DIALOG_WIDTH_5XL,
            SftpDialog::Preview { .. } => SFTP_DIALOG_WIDTH_4XL,
            SftpDialog::Editor { .. } => SFTP_EDITOR_DIALOG_WIDTH_6XL,
            SftpDialog::EditorCloseConfirm { .. } => unreachable!(),
        };
        let height_ratio = match &dialog {
            SftpDialog::Diff { .. } => Some(SFTP_DIFF_DIALOG_HEIGHT_RATIO),
            SftpDialog::Preview { .. } | SftpDialog::Editor { .. } => {
                Some(SFTP_PREVIEW_DIALOG_HEIGHT_RATIO)
            }
            _ => None,
        };
        let header_py = match &dialog {
            SftpDialog::Preview { .. } => 8.0,
            _ => 12.0,
        };
        let show_description =
            !description.is_empty() && !matches!(&dialog, SftpDialog::Preview { .. });
        let edge_owned_dialog = matches!(
            &dialog,
            SftpDialog::Preview { .. } | SftpDialog::Editor { .. } | SftpDialog::Diff { .. }
        );
        let simple_prompt_dialog = matches!(
            &dialog,
            SftpDialog::Delete { .. } | SftpDialog::Rename { .. } | SftpDialog::NewFolder { .. }
        );

        let modern = self.tokens.is_modern_shell();
        let seamless_modern_prompt = modern && simple_prompt_dialog;
        let shell_radius = if modern {
            if simple_prompt_dialog {
                self.tokens.radii.modern_confirm()
            } else {
                self.tokens.radii.modern_modal()
            }
        } else {
            self.tokens.radii.md
        };
        let shell_border = if modern {
            oxideterm_gpui_ui::surface::modern_popover_border_color(&self.tokens)
        } else {
            rgb(theme.border)
        };
        let header_divider = if modern {
            oxideterm_gpui_ui::surface::hairline_divider_color(&self.tokens, false)
        } else {
            rgb(theme.border)
        };
        let outside_dialog = dialog.clone();
        dismissible_dialog_backdrop()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    // Tauri SFTP dialogs are Radix Dialogs. Backdrop clicks map
                    // to their onOpenChange(false) close/cancel path; editor
                    // shells run the same dirty-check path as the close button.
                    match outside_dialog {
                        SftpDialog::Editor { .. } => this.close_editor(true, cx),
                        SftpDialog::Conflict => {
                            this.send(SftpDialogRequest::CancelConflicts, _window, cx)
                        }
                        _ => this.send(SftpDialogRequest::Close, _window, cx),
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(oxideterm_gpui_ui::motion::form_transition(
                &self.tokens,
                "sftp-dialog-presence",
                div()
                    .w(px(width))
                        .max_w(relative(0.9))
                        .max_h(relative(0.9))
                        .when_some(height_ratio, |dialog, ratio| dialog.h(relative(ratio)))
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .rounded(px(shell_radius))
                        .when(modern, |dialog| dialog.clip_rounded())
                        .border_1()
                        .border_color(shell_border)
                        .when(!edge_owned_dialog, |dialog| {
                            // Compact dialogs rely on DialogContent's background behind
                            // padded body content. Full-height preview/editor/diff shells
                            // let header, body, and footer own every edge so GPUI's
                            // rectangular overflow mask cannot expose a second corner color.
                            material_surface(&self.tokens, dialog, MaterialRole::Dialog)
                        })
                        .on_scroll(|_, _, cx| cx.stop_propagation())
                        .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                            cx.stop_propagation();
                        })
                        .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                            &self.tokens,
                        ))
                        .child(
                            div()
                                .px(px(if seamless_modern_prompt { 20.0 } else { 16.0 }))
                                .when(seamless_modern_prompt, |header| {
                                    header.pt(px(18.0)).pb(px(4.0))
                                })
                                .when(!seamless_modern_prompt, |header| {
                                    header
                                        .py(px(header_py))
                                        .border_b_1()
                                        .border_color(header_divider)
                                })
                                // Only edge-owned shells (preview/editor/diff) paint their own
                                // header band; compact dialogs share one unified outer surface.
                                // Modern shells already clip via `.clip_rounded()`.
                                .when(edge_owned_dialog, |header| {
                                    header
                                        .when(!modern, |header| {
                                            header.rounded_t(px(rounded_shell_child_radius(
                                                shell_radius,
                                            )))
                                        })
                                        .bg(rgb(theme.bg_panel))
                                })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.0))
                                    .text_size(px(ui.text_sm))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text_heading))
                                    .when(matches!(&dialog, SftpDialog::Delete { .. }), |row| {
                                        row.child(render_lucide_icon(
                                            LucideIcon::Trash2,
                                            16.0,
                                            rgb(theme.error),
                                        ))
                                    })
                                    .when(
                                        matches!(
                                            &dialog,
                                            SftpDialog::Conflict
                                                | SftpDialog::ExternalEditConflict { .. }
                                        ),
                                        |row| {
                                            row.child(render_lucide_icon(
                                                LucideIcon::AlertTriangle,
                                                18.0,
                                                rgb(theme.warning),
                                            ))
                                        },
                                    )
                                    .when(matches!(&dialog, SftpDialog::Diff { .. }), |row| {
                                        row.child(render_lucide_icon(
                                            LucideIcon::ArrowLeftRight,
                                            16.0,
                                            rgb(theme.accent),
                                        ))
                                    })
                                    .when(matches!(&dialog, SftpDialog::Permissions { .. }), |row| {
                                        row.child(render_lucide_icon(
                                            LucideIcon::Shield,
                                            16.0,
                                            rgb(theme.accent),
                                        ))
                                    })
                                    .when(matches!(&dialog, SftpDialog::Elevate { .. }), |row| {
                                        row.child(render_lucide_icon(
                                            LucideIcon::ShieldAlert,
                                            16.0,
                                            rgb(theme.warning),
                                        ))
                                    })
                                    .when(matches!(&dialog, SftpDialog::Preview { .. }), |row| {
                                        row.font_family(self.mono_font.clone())
                                    })
                                    .child(div().flex_1().min_w_0().child(
                                        self.render_selectable_text_scoped(
                                            "sftp-dialog-title",
                                            &title,
                                            title.clone(),
                                            theme.text_heading,
                                            cx,
                                        ),
                                    ))
                                    .when(
                                        matches!(
                                            &dialog,
                                            SftpDialog::Permissions { .. }
                                                | SftpDialog::Elevate { .. }
                                        ),
                                        |row| {
                                            row.child(self.workspace_icon_action_button(
                                                LucideIcon::X,
                                                ui.size(SFTP_ICON_MD),
                                                rgb(theme.text_muted),
                                                IconButtonOptions::compact(ui.size(24.0)),
                                                |this, _event, window, cx| {
                                                    this.send(SftpDialogRequest::Close, window, cx);
                                                    cx.stop_propagation();
                                                    cx.notify();
                                                },
                                                cx,
                                            ))
                                        },
                                    ),
                            )
                            .when(show_description, |header| {
                                header.child(
                                    div()
                                        .mt(px(6.0))
                                        .text_size(px(if matches!(
                                            &dialog,
                                            SftpDialog::Diff { .. }
                                                | SftpDialog::Permissions { .. }
                                                | SftpDialog::Elevate { .. }
                                        ) {
                                            ui.text_xs
                                        } else {
                                            ui.text_sm
                                        }))
                                        .when(
                                            matches!(&dialog, SftpDialog::Permissions { targets, .. } if targets.len() == 1)
                                                || matches!(&dialog, SftpDialog::Elevate { .. }),
                                            |desc| desc.font_family(self.mono_font.clone()),
                                        )
                                        .text_color(rgb(theme.text_muted))
                                        .when(matches!(&dialog, SftpDialog::Conflict), |desc| {
                                            let remaining = self.sftp_conflict_remaining_count(cx);
                                            desc.flex()
                                                .items_center()
                                                .gap(px(4.0))
                                                .child(self.render_selectable_text_scoped(
                                                    "sftp-dialog-description",
                                                    &title,
                                                    description.clone(),
                                                    theme.text_muted,
                                                    cx,
                                                ))
                                                .when(remaining > 0, |desc| {
                                                    desc.child(
                                                        div().text_color(rgb(theme.warning)).child(
                                                            self.render_selectable_text_scoped(
                                                                "sftp-conflict-remaining",
                                                                remaining,
                                                                self.i18n.t_count(
                                                                    "sftp.conflict.remaining",
                                                                    remaining as u64,
                                                                ),
                                                                theme.warning,
                                                                cx,
                                                            ),
                                                        ),
                                                    )
                                                })
                                        })
                                        .when(!matches!(&dialog, SftpDialog::Conflict), |desc| {
                                            desc.child(self.render_selectable_text_scoped(
                                                "sftp-dialog-description",
                                                &title,
                                                description,
                                                theme.text_muted,
                                                cx,
                                            ))
                                        }),
                                )
                            }),
                    )
                    .child(body)
                    .child(self.render_sftp_dialog_footer(
                        dialog.clone(),
                        primary,
                        has_background,
                        cx,
                    )),
                dialog_visible,
            ))
            .when(!dialog_visible, |backdrop| {
                // Retained exit payloads are visual-only and cannot receive
                // clicks, wheel input, or button activation while fading out.
                backdrop.child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .bottom_0()
                        .left_0()
                        .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                            cx.stop_propagation();
                        })
                        .on_mouse_down(MouseButton::Right, |_event, _window, cx| {
                            cx.stop_propagation();
                        })
                        .on_scroll(|_event, _window, cx| cx.stop_propagation()),
                )
            })
            .into_any_element()
    }

    fn render_sftp_dialog_footer(
        &self,
        dialog: SftpDialog,
        primary: Option<String>,
        _has_background: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let edge_owned_dialog = matches!(
            &dialog,
            SftpDialog::Preview { .. } | SftpDialog::Editor { .. } | SftpDialog::Diff { .. }
        );
        let simple_prompt_dialog = matches!(
            &dialog,
            SftpDialog::Delete { .. } | SftpDialog::Rename { .. } | SftpDialog::NewFolder { .. }
        );
        let (footer_px, footer_py) = match dialog {
            SftpDialog::Preview { .. } | SftpDialog::Editor { .. } | SftpDialog::Diff { .. } => {
                (8.0, 8.0)
            }
            _ => (16.0, 12.0),
        };
        let modern = self.tokens.is_modern_shell();
        let seamless_modern_prompt = modern && simple_prompt_dialog;
        let shell_radius = if modern {
            if simple_prompt_dialog {
                self.tokens.radii.modern_confirm()
            } else {
                self.tokens.radii.modern_modal()
            }
        } else {
            self.tokens.radii.md
        };
        let footer_divider = if modern {
            oxideterm_gpui_ui::surface::hairline_divider_color(&self.tokens, false)
        } else {
            rgb(theme.border)
        };
        let footer = div()
            .px(px(if seamless_modern_prompt {
                20.0
            } else {
                footer_px
            }))
            .when(seamless_modern_prompt, |footer| {
                footer.pt(px(6.0)).pb(px(16.0))
            })
            .when(!seamless_modern_prompt, |footer| {
                footer
                    .py(px(footer_py))
                    .border_t_1()
                    .border_color(footer_divider)
            })
            // Only edge-owned shells paint a separate opaque footer strip; compact
            // dialogs stay on one unified dialog material surface.
            // Modern shells already clip via `.clip_rounded()`.
            .when(edge_owned_dialog, |footer| {
                footer
                    .when(!modern, |footer| {
                        footer.rounded_b(px(rounded_shell_child_radius(shell_radius)))
                    })
                    .bg(rgb(theme.bg_panel))
            })
            .flex()
            .flex_row()
            .flex_wrap()
            .justify_end()
            .gap(px(8.0));

        if let SftpDialog::Preview { name } = dialog.clone() {
            let (path, markdown_source_mode, can_download) = {
                let sftp = self.sftp_view().read(cx);
                (
                    sftp.preview_path.clone().unwrap_or_default(),
                    sftp.preview_markdown_source_mode,
                    sftp.preview_pane == Some(SftpPane::Remote) && sftp.preview_path.is_some(),
                )
            };
            let can_compare = self.can_compare_sftp_preview(&name, cx);
            let can_edit = self.can_edit_sftp_preview(cx);
            let is_markdown = self.sftp_preview_is_markdown_content(cx);
            return footer
                .justify_between()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .px(px(8.0))
                        .truncate()
                        .text_size(px(ui.text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(path),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .when(is_markdown, |actions| {
                            let label = if markdown_source_mode {
                                self.i18n.t("sftp.preview.rendered")
                            } else {
                                self.i18n.t("sftp.preview.source")
                            };
                            actions.child(self.render_sftp_text_button(
                                label,
                                false,
                                cx.listener(|this, _event, _window, cx| {
                                    this.sftp_view().update(cx, |sftp, cx| {
                                        sftp.toggle_preview_source(cx);
                                    });
                                    cx.stop_propagation();
                                }),
                            ))
                        })
                        .when(can_edit, |actions| {
                            let name = name.clone();
                            actions.child(self.render_sftp_text_button(
                                self.i18n.t("sftp.preview.edit"),
                                true,
                                cx.listener(move |this, _event, window, cx| {
                                    this.sftp_view().update(cx, |sftp, cx| {
                                        sftp.open_preview_editor(
                                            &name,
                                            this.tokens,
                                            &this.editor_preferences,
                                            &this.i18n,
                                            this.search_labels.clone(),
                                            window,
                                            cx,
                                        );
                                    });
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ))
                        })
                        .when(can_compare, |actions| {
                            let name = name.clone();
                            actions.child(self.render_sftp_text_button(
                                self.i18n.t("sftp.preview.compare"),
                                false,
                                cx.listener(move |this, _event, window, cx| {
                                    #[cfg(target_family = "wasm")]
                                    if matches!(
                                        this.sftp_view().read(cx).pair_primary_remote_id,
                                        Some(SftpRemoteId::DeviceFolder(_))
                                    ) {
                                        this.send(
                                            SftpDialogRequest::CompareDeviceFile(name.clone()),
                                            window,
                                            cx,
                                        );
                                        cx.stop_propagation();
                                        return;
                                    }
                                    let _ = window;
                                    this.sftp_view().update(cx, |state, cx| {
                                        state.compare_preview(&name, &this.i18n, cx)
                                    });
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ))
                        })
                        .when(can_download, |actions| {
                            let name = name.clone();
                            actions.child(self.render_sftp_text_button(
                                self.i18n.t("sftp.preview.download"),
                                false,
                                cx.listener(move |this, _event, _window, cx| {
                                    this.send(
                                        SftpDialogRequest::Download(name.clone()),
                                        _window,
                                        cx,
                                    );
                                    this.send(SftpDialogRequest::Close, _window, cx);
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ))
                        })
                        .child(self.render_sftp_text_button(
                            self.i18n.t("sftp.preview.close"),
                            false,
                            cx.listener(|this, _event, _window, cx| {
                                this.send(SftpDialogRequest::Close, _window, cx);
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )),
                )
                .into_any_element();
        }

        if let SftpDialog::Editor { .. } = dialog.clone() {
            let (path, saving, dirty) = {
                let sftp = self.sftp_view().read(cx);
                (
                    sftp.preview_path.clone().unwrap_or_default(),
                    sftp.preview_editor_saving,
                    sftp.preview_editor_dirty,
                )
            };
            let save_label = if saving {
                self.i18n.t("sftp.preview.saving")
            } else {
                self.i18n.t("sftp.preview.save")
            };
            return footer
                .justify_between()
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .px(px(8.0))
                        .truncate()
                        .text_size(px(ui.text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(path),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(self.render_sftp_text_button_disabled(
                            save_label,
                            true,
                            saving || !dirty,
                            cx.listener(move |this, _event, _window, cx| {
                                if !saving && dirty {
                                    this.sftp_view()
                                        .update(cx, |state, cx| state.save_editor(cx));
                                }
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ))
                        .child(self.render_sftp_text_button(
                            self.i18n.t("sftp.preview.close"),
                            false,
                            cx.listener(|this, _event, _window, cx| {
                                this.close_editor(true, cx);
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )),
                )
                .into_any_element();
        }

        if let SftpDialog::EditorCloseConfirm { name } = dialog.clone() {
            return footer
                .child(self.render_sftp_text_button(
                    self.i18n.t("sftp.dialogs.cancel"),
                    false,
                    cx.listener(move |this, _event, window, cx| {
                        this.restore_editor(name.clone(), window, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ))
                .child(self.render_sftp_text_button(
                    self.i18n.t("sftp.preview.discard"),
                    true,
                    cx.listener(|this, _event, _window, cx| {
                        this.close_editor(false, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ))
                .into_any_element();
        }

        if let SftpDialog::Diff { view } = &dialog {
            let stats = view.read(cx).stats();
            return footer
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_1()
                        .min_w(px(0.0))
                        .text_size(px(ui.text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(
                            self.i18n
                                .t_count("sftp.diff.unchanged", stats.unchanged as u64),
                        )
                        .child(", ")
                        .child(
                            div()
                                .text_color(rgb(theme.success))
                                .child(self.i18n.t_count("sftp.diff.added", stats.added as u64)),
                        )
                        .child(", ")
                        .child(
                            div().text_color(rgb(theme.error)).child(
                                self.i18n.t_count("sftp.diff.removed", stats.removed as u64),
                            ),
                        ),
                )
                .child(self.render_sftp_text_button(
                    self.i18n.t("sftp.diff.close"),
                    false,
                    cx.listener(|this, _event, _window, cx| {
                        this.send(SftpDialogRequest::Close, _window, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ))
                .into_any_element();
        }

        if matches!(dialog, SftpDialog::Conflict) {
            let source_newer = self
                .sftp_view()
                .read(cx)
                .conflict_state
                .as_ref()
                .and_then(|state| state.conflicts.get(state.current_index))
                .and_then(|conflict| Some(conflict.source_modified? > conflict.target_modified?));
            return footer
                .justify_between()
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(self.render_sftp_button_variant(
                            self.i18n.t("sftp.conflict.skip"),
                            SftpButtonVariant::Ghost,
                            cx.listener(|this, _event, _window, cx| {
                                this.send(
                                    SftpDialogRequest::Resolve(SftpConflictResolution::Skip),
                                    _window,
                                    cx,
                                );
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ))
                        .when(source_newer.is_some(), |actions| {
                            actions.child(self.render_sftp_button_variant(
                                self.i18n.t("sftp.conflict.skip_older"),
                                SftpButtonVariant::Ghost,
                                cx.listener(|this, _event, _window, cx| {
                                    this.send(
                                        SftpDialogRequest::Resolve(
                                            SftpConflictResolution::SkipOlder,
                                        ),
                                        _window,
                                        cx,
                                    );
                                    cx.stop_propagation();
                                    cx.notify();
                                }),
                            ))
                        }),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(self.render_sftp_button_variant(
                            self.i18n.t("sftp.conflict.keep_both"),
                            SftpButtonVariant::Default,
                            cx.listener(|this, _event, _window, cx| {
                                this.send(
                                    SftpDialogRequest::Resolve(SftpConflictResolution::Rename),
                                    _window,
                                    cx,
                                );
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ))
                        .child(self.render_sftp_button_variant(
                            self.i18n.t("sftp.conflict.overwrite"),
                            SftpButtonVariant::Destructive,
                            cx.listener(|this, _event, _window, cx| {
                                this.send(
                                    SftpDialogRequest::Resolve(SftpConflictResolution::Overwrite),
                                    _window,
                                    cx,
                                );
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )),
                )
                .into_any_element();
        }

        if let SftpDialog::ExternalEditConflict { session_id, .. } = dialog.clone() {
            let sid_keep = session_id.clone();
            let sid_reload = session_id.clone();
            let sid_overwrite = session_id;
            return footer
                .justify_between()
                .child(self.render_sftp_button_variant(
                    self.i18n.t("sftp.external_edit.conflict_keep_local"),
                    SftpButtonVariant::Ghost,
                    cx.listener(move |this, _event, window, cx| {
                        this.send(
                            SftpDialogRequest::ResolveExternalEditConflict {
                                session_id: sid_keep.clone(),
                                resolution: SftpExternalEditConflictResolution::KeepLocal,
                            },
                            window,
                            cx,
                        );
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ))
                .child(
                    div()
                        .flex()
                        .gap(px(8.0))
                        .child(self.render_sftp_button_variant(
                            self.i18n.t("sftp.external_edit.conflict_reload"),
                            SftpButtonVariant::Secondary,
                            cx.listener(move |this, _event, window, cx| {
                                this.send(
                                    SftpDialogRequest::ResolveExternalEditConflict {
                                        session_id: sid_reload.clone(),
                                        resolution:
                                            SftpExternalEditConflictResolution::ReloadRemote,
                                    },
                                    window,
                                    cx,
                                );
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ))
                        .child(self.render_sftp_button_variant(
                            self.i18n.t("sftp.external_edit.conflict_overwrite"),
                            SftpButtonVariant::Destructive,
                            cx.listener(move |this, _event, window, cx| {
                                this.send(
                                    SftpDialogRequest::ResolveExternalEditConflict {
                                        session_id: sid_overwrite.clone(),
                                        resolution: SftpExternalEditConflictResolution::Overwrite,
                                    },
                                    window,
                                    cx,
                                );
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )),
                )
                .into_any_element();
        }

        let primary_disabled = (matches!(&dialog, SftpDialog::Permissions { .. })
            && !self.sftp_view().read(cx).can_submit_permissions())
            || (matches!(&dialog, SftpDialog::Elevate { .. })
                && !self.sftp_view().read(cx).can_submit_elevation());

        let primary_destructive = matches!(&dialog, SftpDialog::Delete { .. });

        footer
            .child(self.render_sftp_text_button(
                self.i18n.t("sftp.dialogs.cancel"),
                false,
                cx.listener(|this, _event, _window, cx| {
                    this.send(SftpDialogRequest::Close, _window, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
            ))
            .when_some(primary, |footer, label| {
                let variant = if primary_destructive {
                    SftpButtonVariant::Destructive
                } else {
                    SftpButtonVariant::Default
                };
                footer.child(crate::style::render_sftp_button_variant_with_disabled(
                    &self.tokens,
                    label,
                    variant,
                    primary_disabled,
                    cx.listener(|this, _event, _window, cx| {
                        this.send(SftpDialogRequest::Accept, _window, cx);
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ))
            })
            .into_any_element()
    }
}
