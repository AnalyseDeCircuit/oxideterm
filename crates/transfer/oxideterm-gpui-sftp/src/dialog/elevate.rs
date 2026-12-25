// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_sftp::SftpElevationError;

impl SftpDialogView {
    fn format_elevation_error(&self, error: &SftpElevationError) -> String {
        match error {
            SftpElevationError::InvalidUser(_) => self.i18n.t("sftp.elevation.error_invalid_user"),
            SftpElevationError::InvalidServerPath(_) => {
                self.i18n.t("sftp.elevation.error_invalid_server_path")
            }
            SftpElevationError::InternalSftpOnly => {
                self.i18n.t("sftp.elevation.error_internal_sftp_only")
            }
            SftpElevationError::RequireTty => self.i18n.t("sftp.elevation.error_require_tty"),
            SftpElevationError::PasswordRequired => {
                self.i18n.t("sftp.elevation.error_password_required")
            }
            SftpElevationError::AuthFailed => self.i18n.t("sftp.elevation.error_auth_failed"),
            SftpElevationError::NotPermitted => self.i18n.t("sftp.elevation.error_not_permitted"),
            SftpElevationError::SudoUnavailable => {
                self.i18n.t("sftp.elevation.error_sudo_unavailable")
            }
            SftpElevationError::Timeout => self.i18n.t("sftp.elevation.error_timeout"),
            SftpElevationError::Transport(detail) => self
                .i18n
                .t("sftp.elevation.error_transport")
                .replace("{{error}}", detail),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_sftp_elevate_body(
        &self,
        saved_credentials: &[SftpElevationCredentialChoice],
        selected_credential: Option<usize>,
        advanced_expanded: bool,
        submitting: bool,
        error: Option<&SftpElevationError>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = self.sftp_ui_metrics();
        let theme = self.tokens.ui;
        let (focused_input, user_value, password_value, server_path_value) = {
            let sftp = self.sftp_view().read(cx);
            (
                sftp.focused_input,
                sftp.dialog_elevate_user.clone(),
                sftp.dialog_elevate_password.clone(),
                sftp.dialog_elevate_server_path.clone(),
            )
        };
        let user_focused = focused_input == Some(SftpInput::ElevateUser);
        let password_focused = focused_input == Some(SftpInput::ElevatePassword);
        let server_path_focused = focused_input == Some(SftpInput::ElevateServerPath);
        let using_saved = selected_credential.is_some();

        let render_field_label = |label: String| {
            div()
                .text_size(px(ui.text_xs))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(theme.text))
                .child(label)
        };

        let mut body = div()
            .px(px(16.0))
            .py(px(14.0))
            .flex()
            .flex_col()
            .gap(px(12.0));

        if let Some(err) = error {
            let message = self.format_elevation_error(err);
            body = body.child(
                div()
                    .w_full()
                    .px(px(10.0))
                    .py(px(8.0))
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgba((theme.error << 8) | 0x66))
                    .bg(rgba((theme.error << 8) | 0x1a))
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .child(div().pt(px(1.0)).flex_none().child(render_lucide_icon(
                        LucideIcon::AlertTriangle,
                        ui.size(SFTP_ICON_MD),
                        rgb(theme.error),
                    )))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .text_size(px(ui.text_xs))
                            .text_color(rgb(theme.text))
                            .child(message),
                    ),
            );
        }

        if !saved_credentials.is_empty() {
            let chips = div().w_full().flex().flex_wrap().gap(px(6.0)).children(
                saved_credentials.iter().enumerate().map(|(index, choice)| {
                    let active = selected_credential == Some(index);
                    div()
                        .id(("sftp-elevate-cred", index))
                        .h(px(ui.size(26.0)))
                        .px(px(10.0))
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(if active {
                            rgb(theme.accent)
                        } else {
                            rgb(theme.border)
                        })
                        .bg(if active {
                            rgba((theme.accent << 8) | 0x1f)
                        } else {
                            rgb(theme.bg_panel)
                        })
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .text_size(px(ui.text_xs))
                        .text_color(if active {
                            rgb(theme.accent)
                        } else {
                            rgb(theme.text)
                        })
                        .when(!submitting, |chip| {
                            chip.cursor_pointer()
                                .hover(move |chip| {
                                    chip.bg(if active {
                                        rgba((theme.accent << 8) | 0x29)
                                    } else {
                                        rgb(theme.bg_hover)
                                    })
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _event, _window, cx| {
                                        this.sftp_view().update(cx, |sftp, cx| {
                                            sftp.select_elevate_credential(Some(index), cx);
                                        });
                                        cx.stop_propagation();
                                    }),
                                )
                        })
                        .child(render_lucide_icon(
                            LucideIcon::KeyRound,
                            ui.size(SFTP_ICON_SM),
                            if active {
                                rgb(theme.accent)
                            } else {
                                rgb(theme.text_muted)
                            },
                        ))
                        .child(div().truncate().child(choice.label.clone()))
                }),
            );

            body = body.child(
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(6.0))
                    .child(render_field_label(
                        self.i18n.t("sftp.elevation.saved_credentials"),
                    ))
                    .child(chips),
            );
        }

        // Target user field
        body = body.child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(render_field_label(
                    self.i18n.t("sftp.elevation.target_user"),
                ))
                .child(
                    div()
                        .w_full()
                        .h(px(ui.size(32.0)))
                        .rounded(px(self.tokens.radii.md))
                        .border_1()
                        .border_color(if user_focused {
                            rgb(theme.accent)
                        } else {
                            rgb(theme.border)
                        })
                        .bg(rgb(theme.bg))
                        .px(px(10.0))
                        .flex()
                        .items_center()
                        .font_family(self.mono_font.clone())
                        .child(self.render_sftp_inline_text(
                            SftpInput::ElevateUser,
                            None,
                            &user_value,
                            "sftp.elevation.target_user_placeholder",
                            user_focused,
                            cx,
                        ))
                        .when(!submitting, |field| {
                            field.on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, _window, cx| {
                                    this.sftp_view().update(cx, |sftp, cx| {
                                        if sftp.set_input_focus(Some(SftpInput::ElevateUser), cx) {
                                            cx.notify();
                                        }
                                    });
                                    cx.stop_propagation();
                                }),
                            )
                        }),
                ),
        );

        // Password field (secret-masked, or saved credential notice when a saved credential is selected)
        let password_box = if using_saved {
            div()
                .w_full()
                .h(px(ui.size(32.0)))
                .rounded(px(self.tokens.radii.md))
                .border_1()
                .border_color(rgb(theme.border))
                .bg(rgb(theme.bg_panel))
                .px(px(10.0))
                .flex()
                .items_center()
                .gap(px(6.0))
                .text_size(px(ui.text_xs))
                .text_color(rgb(theme.text_muted))
                .when(!submitting, |box_el| {
                    box_el
                        .cursor_pointer()
                        .hover(|box_el| box_el.bg(rgb(theme.bg_hover)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, _window, cx| {
                                this.sftp_view().update(cx, |sftp, cx| {
                                    sftp.select_elevate_credential(None, cx);
                                });
                                cx.stop_propagation();
                            }),
                        )
                })
                .child(render_lucide_icon(
                    LucideIcon::KeyRound,
                    ui.size(SFTP_ICON_SM),
                    rgb(theme.accent),
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .child(self.i18n.t("sftp.elevation.using_saved_credential")),
                )
        } else {
            div()
                .w_full()
                .h(px(ui.size(32.0)))
                .rounded(px(self.tokens.radii.md))
                .border_1()
                .border_color(if password_focused {
                    rgb(theme.accent)
                } else {
                    rgb(theme.border)
                })
                .bg(rgb(theme.bg))
                .px(px(10.0))
                .flex()
                .items_center()
                .child(self.render_sftp_inline_text_secret(
                    SftpInput::ElevatePassword,
                    None,
                    &password_value,
                    "sftp.elevation.password_placeholder",
                    password_focused,
                    cx,
                ))
                .when(!submitting, |field| {
                    field.on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, _window, cx| {
                            this.sftp_view().update(cx, |sftp, cx| {
                                if sftp.set_input_focus(Some(SftpInput::ElevatePassword), cx) {
                                    cx.notify();
                                }
                            });
                            cx.stop_propagation();
                        }),
                    )
                })
        };

        body = body.child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(6.0))
                .child(render_field_label(self.i18n.t("sftp.elevation.password")))
                .child(password_box),
        );

        // Collapsible advanced section: custom sftp-server binary path
        body = body.child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(
                    div()
                        .id("sftp-elevate-advanced-toggle")
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .py(px(2.0))
                        .cursor_pointer()
                        .text_size(px(ui.text_xs))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(theme.text_muted))
                        .hover(|row| row.text_color(rgb(theme.text)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, _window, cx| {
                                this.sftp_view().update(cx, |sftp, cx| {
                                    sftp.toggle_elevate_advanced(cx);
                                });
                                cx.stop_propagation();
                            }),
                        )
                        .child(render_lucide_icon(
                            if advanced_expanded {
                                LucideIcon::ChevronDown
                            } else {
                                LucideIcon::ChevronRight
                            },
                            ui.size(SFTP_ICON_SM),
                            rgb(theme.text_muted),
                        ))
                        .child(self.i18n.t("sftp.elevation.advanced")),
                )
                .when(advanced_expanded, |section| {
                    section.child(
                        div()
                            .w_full()
                            .flex()
                            .flex_col()
                            .gap(px(6.0))
                            .child(render_field_label(
                                self.i18n.t("sftp.elevation.server_path"),
                            ))
                            .child(
                                div()
                                    .w_full()
                                    .h(px(ui.size(32.0)))
                                    .rounded(px(self.tokens.radii.md))
                                    .border_1()
                                    .border_color(if server_path_focused {
                                        rgb(theme.accent)
                                    } else {
                                        rgb(theme.border)
                                    })
                                    .bg(rgb(theme.bg))
                                    .px(px(10.0))
                                    .flex()
                                    .items_center()
                                    .font_family(self.mono_font.clone())
                                    .child(self.render_sftp_inline_text(
                                        SftpInput::ElevateServerPath,
                                        None,
                                        &server_path_value,
                                        "sftp.elevation.server_path_placeholder",
                                        server_path_focused,
                                        cx,
                                    ))
                                    .when(!submitting, |field| {
                                        field.on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _event, _window, cx| {
                                                this.sftp_view().update(cx, |sftp, cx| {
                                                    if sftp.set_input_focus(
                                                        Some(SftpInput::ElevateServerPath),
                                                        cx,
                                                    ) {
                                                        cx.notify();
                                                    }
                                                });
                                                cx.stop_propagation();
                                            }),
                                        )
                                    }),
                            ),
                    )
                }),
        );

        body.into_any_element()
    }
}
