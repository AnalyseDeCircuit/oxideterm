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
        tokens: &ThemeTokens,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.mux_user_selector_supported(connection_id) {
            return None;
        }
        let theme = tokens.ui;
        let user = &self.host_tmux.user;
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
        let password_needed_hint = i18n.t("sidebar.host_tmux.users.password_needed");
        let tooltip_tokens = *tokens;
        let sudo_user_for_dialog = effective_user.clone();

        let lock_button = is_sudo.then(|| {
            div()
                .id("host-mux-user-lock")
                .size(px(24.0))
                .flex_none()
                .rounded(px(tokens.radii.sm))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .tooltip(move |_, cx| {
                    oxideterm_gpui_ui::tooltip::tooltip_view(
                        tooltip_tokens,
                        password_needed_hint.clone(),
                        None,
                        cx,
                    )
                })
                .hover(move |style| style.bg(rgb(theme.bg_hover)))
                .child(render_lucide_icon(
                    if needs_password {
                        "lucide/lock.svg"
                    } else {
                        "lucide/key-round.svg"
                    },
                    12.0,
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

        let mut popup = select_overlay_popup_with_max_height(tokens, 160.0, 248.0)
            .id("host-mux-user-dropdown")
            .w_full();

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

        let menu = user.menu_open.then(|| {
            // Backdrop handles outside/trigger dismissal in bubble phase so
            // clicking the trigger while open closes instead of re-toggling.
            let backdrop = deferred(
                anchored()
                    .anchor(Corner::TopLeft)
                    .position(gpui::point(px(0.0), px(0.0)))
                    .child(
                        div()
                            .w(px(10_000.0))
                            .h(px(10_000.0))
                            .bg(rgba(0x00000000))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, _window, cx| {
                                    this.close_mux_user_menu(cx);
                                    cx.stop_propagation();
                                }),
                            ),
                    ),
            )
            .with_priority(0);
            let popup_layer = deferred(
                anchored()
                    .anchor(Corner::TopLeft)
                    .snap_to_window_with_margin(px(8.0))
                    .child(popup),
            )
            .with_priority(1);
            div()
                .absolute()
                .left_0()
                .right_0()
                .top_full()
                .pt(px(4.0))
                .child(backdrop)
                .child(popup_layer)
        });

        let trigger = div()
            .id("host-mux-user-trigger")
            .flex_1()
            .min_w_0()
            .h(px(28.0))
            .px(px(8.0))
            .rounded(px(tokens.radii.sm))
            .border_1()
            .border_color(rgb(theme.border))
            .bg(rgb(theme.bg_panel))
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .hover(move |style| style.bg(rgb(theme.bg_hover)))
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
                        .px_1()
                        .rounded(px(tokens.radii.sm))
                        .bg(rgba((theme.accent << 8) | 0x1f))
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .text_color(rgb(theme.accent))
                        .child("sudo"),
                )
            })
            .children(lock_button)
            .child(render_lucide_icon(
                "lucide/chevron-down.svg",
                12.0,
                rgb(theme.text_muted),
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.toggle_mux_user_menu(cx);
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
                .px_3()
                .py_1()
                .flex()
                .flex_col()
                .gap_1()
                .border_b_1()
                .border_color(crate::helpers::host_tools_divider(tokens))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .min_w_0()
                        .text_size(px(tokens.metrics.ui_text_2xs))
                        .text_color(rgb(theme.text_muted))
                        .child(
                            div()
                                .flex_none()
                                .child(i18n.t("sidebar.host_tmux.users.label")),
                        )
                        .child(
                            div()
                                .relative()
                                .flex_1()
                                .min_w_0()
                                .child(trigger)
                                .children(menu),
                        ),
                )
                .when_some(sudo_error, |bar, error| {
                    bar.child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_2xs))
                            .text_color(rgb(theme.error))
                            .child(error),
                    )
                })
                .into_any_element(),
        )
    }
}
