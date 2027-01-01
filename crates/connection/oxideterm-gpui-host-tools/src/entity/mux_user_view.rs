use super::*;
use gpui::{Corner, anchored, deferred};
use oxideterm_connection_monitor::mux_user::MuxSudoFailure;
use oxideterm_gpui_ui::select::{
    select_option_action, select_option_element_highlighted, select_option_highlighted,
    select_overlay_popup_with_max_height, select_separator,
};

pub(crate) fn mux_sudo_failure_text(i18n: &I18n, kind: MuxSudoFailure) -> String {
    match kind {
        MuxSudoFailure::RequireTty => i18n.t("sidebar.host_tmux.users.error_tty"),
        MuxSudoFailure::PasswordRequired => {
            i18n.t("sidebar.host_tmux.users.error_password_required")
        }
        MuxSudoFailure::AuthFailed => i18n.t("sidebar.host_tmux.users.error_auth_failed"),
        MuxSudoFailure::NotPermitted => i18n.t("sidebar.host_tmux.users.error_not_permitted"),
        MuxSudoFailure::SudoUnavailable => i18n.t("sidebar.host_tmux.users.error_sudo_unavailable"),
    }
}

impl HostToolsEntity {
    pub fn set_sudo_credentials_bridge(
        &mut self,
        bridge: std::sync::Arc<dyn HostToolsSudoCredentials>,
    ) {
        self.sudo_credentials = Some(bridge);
    }

    pub(crate) fn render_mux_user_bar(
        &self,
        connection_id: &str,
        sidebar_width: f32,
        tokens: &ThemeTokens,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.mux_user_selector_supported(connection_id) {
            return None;
        }
        let theme = tokens.ui;
        let modern = tokens.is_modern_shell();
        let user = &self.host_tmux.user;
        let open = user.menu_open;
        let effective_user = user
            .selected_user
            .as_deref()
            .or(user.login_user.as_deref())
            .map(str::to_owned);
        let current_label = effective_user
            .clone()
            .unwrap_or_else(|| i18n.t("sidebar.host_tmux.users.loading"));
        let is_sudo = self.mux_selected_sudo_user(connection_id).is_some();
        let needs_password = is_sudo
            && effective_user
                .as_deref()
                .is_some_and(|u| !user.sudo_passwords.contains_key(u));
        let lock_tooltip = if needs_password {
            i18n.t("sidebar.host_tmux.users.password_needed")
        } else {
            i18n.t_with(
                "sidebar.host_tmux.users.sudo_title",
                &[("user", effective_user.as_deref().unwrap_or_default())],
            )
        };
        let tooltip_tokens = *tokens;
        let sudo_user_for_dialog = effective_user.clone();

        let control_bg = oxideterm_gpui_ui::control_soft_fill_color(tokens);
        let control_hover_bg = oxideterm_gpui_ui::control_soft_hover_color(tokens);
        let control_border = oxideterm_gpui_ui::control_border_color(tokens);
        let control_hover_border = oxideterm_gpui_ui::control_hover_border_color(tokens);
        let control_radius = if modern {
            tokens.radii.md
        } else {
            tokens.radii.sm
        };
        let control_height = 30.0_f32;

        // Place the sudo credential button next to the trigger instead of nesting
        // an interactive button inside the dropdown trigger.
        let lock_button = is_sudo.then(|| {
            let lock_border = if needs_password {
                rgba((theme.warning << 8) | 0x66)
            } else {
                control_border
            };
            let lock_bg = if needs_password {
                rgba((theme.warning << 8) | if theme.is_light() { 0x14 } else { 0x1c })
            } else {
                control_bg
            };
            div()
                .id("host-mux-user-lock")
                .size(px(control_height))
                .flex_none()
                .rounded(px(control_radius))
                .border_1()
                .border_color(lock_border)
                .bg(lock_bg)
                .when(modern, |btn| {
                    btn.shadow(oxideterm_gpui_ui::modern_control_shadow(tokens))
                })
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .tooltip(move |_, cx| {
                    oxideterm_gpui_ui::tooltip::tooltip_view(
                        tooltip_tokens,
                        lock_tooltip.clone(),
                        None,
                        cx,
                    )
                })
                .hover(move |style| {
                    style
                        .bg(control_hover_bg)
                        .border_color(control_hover_border)
                })
                .child(render_lucide_icon(
                    if needs_password {
                        "lucide/lock.svg"
                    } else {
                        "lucide/key-round.svg"
                    },
                    13.0,
                    rgb(if needs_password {
                        theme.warning
                    } else {
                        theme.text_muted
                    }),
                ))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, window, cx| {
                        cx.stop_propagation();
                        if let Some(target) = sudo_user_for_dialog.clone() {
                            this.open_mux_sudo_dialog_from_view(&target, window, cx);
                        }
                    }),
                )
        });

        let popup_width = (sidebar_width - 24.0).clamp(180.0, 280.0);
        let max_height = tokens.metrics.ui_select_max_height.min(248.0);
        let mut popup = select_overlay_popup_with_max_height(tokens, popup_width, max_height)
            .id("host-mux-user-dropdown")
            .occlude()
            .track_scroll(&user.menu_scroll)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.close_mux_user_menu(cx);
            }));

        let loading = user.list_task.is_some();
        if loading && user.users.is_empty() {
            popup = popup.child(
                div()
                    .px_2()
                    .py_1()
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .text_color(rgb(theme.text_muted))
                    .child(i18n.t("sidebar.host_tmux.users.loading")),
            );
        } else if user.failed && user.users.is_empty() {
            popup = popup.child(select_option_action(
                select_option_highlighted(
                    tokens,
                    i18n.t("sidebar.host_tools_polling.retry"),
                    false,
                    false,
                ),
                false,
                false,
                cx.listener(|this, _event, _window, cx| {
                    this.host_tmux.user.menu_open = false;
                    this.refresh_mux_user_list(cx);
                    cx.stop_propagation();
                }),
            ));
        } else if user.users.is_empty() {
            popup = popup.child(
                div()
                    .px_2()
                    .py_1()
                    .text_size(px(tokens.metrics.ui_text_2xs))
                    .text_color(rgb(theme.text_muted))
                    .child(i18n.t("sidebar.host_tmux.users.empty")),
            );
        }

        for name in &user.users {
            let is_login_user = user.login_user.as_deref() == Some(name.as_str());
            let selected = effective_user.as_deref() == Some(name.as_str());
            let user_name = name.clone();
            let label_row = div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .min_w_0()
                .child(div().min_w_0().flex_1().truncate().child(name.clone()))
                .when(is_login_user, |row| {
                    row.child(
                        div()
                            .flex_none()
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.text_muted))
                            .child(i18n.t("sidebar.host_tmux.users.current_user")),
                    )
                });
            popup = popup.child(select_option_action(
                select_option_element_highlighted(tokens, label_row, selected, false),
                false,
                false,
                cx.listener(move |this, _event, _window, cx| {
                    this.select_mux_user(&user_name, cx);
                    cx.stop_propagation();
                }),
            ));
        }

        if !user.users.is_empty() {
            popup = popup
                .child(select_separator(tokens))
                .child(select_option_action(
                    select_option_highlighted(
                        tokens,
                        i18n.t("sidebar.host_tmux.users.refresh"),
                        false,
                        false,
                    ),
                    loading,
                    loading,
                    cx.listener(|this, _event, _window, cx| {
                        this.host_tmux.user.menu_open = false;
                        this.refresh_mux_user_list(cx);
                        cx.stop_propagation();
                    }),
                ));
        }

        let menu = open.then(|| {
            div()
                .absolute()
                .left_0()
                .top_full()
                .pt(px(4.0))
                .child(deferred(
                    anchored()
                        .anchor(Corner::TopLeft)
                        .snap_to_window_with_margin(px(8.0))
                        .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                            tokens,
                            "host-mux-user-menu-motion",
                            div().child(popup),
                            -6.0,
                            gpui::point(0.5, 0.0),
                        )),
                ))
        });

        let trigger_border = if open {
            rgb(theme.accent).into()
        } else {
            control_border
        };
        let trigger_hover_border = if open {
            rgb(theme.accent).into()
        } else {
            control_hover_border
        };
        let trigger = div()
            .id("host-mux-user-trigger")
            .w_full()
            .min_w_0()
            .h(px(control_height))
            .px(px(8.0))
            .rounded(px(control_radius))
            .border_1()
            .border_color(trigger_border)
            .bg(control_bg)
            .when(modern, |trigger| {
                trigger.shadow(oxideterm_gpui_ui::modern_control_shadow(tokens))
            })
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(tokens.metrics.ui_text_xs))
            .cursor_pointer()
            .hover(move |style| {
                style
                    .bg(control_hover_bg)
                    .border_color(trigger_hover_border)
            })
            .child(div().flex_none().child(render_lucide_icon(
                "lucide/user-round.svg",
                12.0,
                rgb(if open { theme.accent } else { theme.text_muted }),
            )))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_color(rgb(theme.text))
                    .child(current_label),
            )
            .when(is_sudo, |row| {
                row.child(
                    div()
                        .flex_none()
                        .px(px(5.0))
                        .py(px(1.0))
                        .rounded(px(tokens.radii.sm))
                        .bg(rgba((theme.accent << 8) | 0x1f))
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(theme.accent))
                        .child("sudo"),
                )
            })
            .child(
                div().flex_none().child(
                    svg()
                        .path("lucide/chevron-down.svg")
                        .size(px(12.0))
                        .text_color(rgb(if open { theme.accent } else { theme.text_muted }))
                        .when(open, |icon| {
                            icon.with_transformation(gpui::Transformation::rotate(gpui::radians(
                                std::f32::consts::PI,
                            )))
                        }),
                ),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    // Outside-down capture already closed an open popup on this click.
                    if !open {
                        this.toggle_mux_user_menu(cx);
                    }
                    cx.stop_propagation();
                }),
            );

        let sudo_error = user
            .sudo_error
            .map(|kind| mux_sudo_failure_text(i18n, kind));
        Some(
            div()
                .flex_none()
                .w_full()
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
                        .gap(px(6.0))
                        .child(
                            div()
                                .flex_none()
                                .text_size(px(tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.text_muted))
                                .child(i18n.t("sidebar.host_tmux.users.label")),
                        )
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .child(trigger)
                                .children(menu),
                        )
                        .children(lock_button),
                )
                .when_some(sudo_error, |bar, error| {
                    bar.child(
                        div()
                            .w_full()
                            .min_w_0()
                            .flex()
                            .items_start()
                            .gap(px(5.0))
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.error))
                            .child(div().flex_none().pt(px(1.0)).child(render_lucide_icon(
                                "lucide/alert-circle.svg",
                                12.0,
                                rgb(theme.error),
                            )))
                            .child(div().flex_1().min_w_0().child(error)),
                    )
                })
                .into_any_element(),
        )
    }
}
