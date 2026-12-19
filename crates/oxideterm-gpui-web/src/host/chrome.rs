use super::*;
use oxideterm_gpui_connections::session_manager::SessionManagerOpenTarget;
use oxideterm_gpui_shell::welcome::{
    BrandIcon, RecentConnection, TerminalLaunch, WelcomeActions, WelcomeHost, WelcomePage,
    WelcomeRecentKind,
};
use oxideterm_gpui_ui::{
    button::{ButtonRadius, IconButtonOptions, icon_button},
    tooltip::tooltip_view,
};
use oxideterm_settings_model::{
    AppearanceSchemeError, apply_appearance_mode, next_appearance_scheme,
};

pub(super) fn glyph(icon: LucideIcon, size: f32, color: u32) -> AnyElement {
    svg()
        .path(icon.path())
        .size(px(size))
        .text_color(rgb(color))
        .into_any_element()
}

impl Workspace {
    pub(crate) fn chrome_divider(&self) -> Rgba {
        self.divider(0x66)
    }
    pub(super) fn divider(&self, opaque: u32) -> Rgba {
        let alpha = if self.wallpaper.is_some() {
            opaque.min(0x26)
        } else {
            opaque
        };
        rgba((self.tokens.ui.border << 8) | alpha)
    }
    pub(super) fn chrome_fill(&self, color: u32) -> Rgba {
        let alpha =
            (self.tokens.metrics.sidebar_vibrancy_alpha.clamp(0., 1.) * 255.).round() as u32;
        oxideterm_gpui_ui::color_for_background(color, self.window_wallpaper().is_some(), alpha)
    }

    pub(crate) fn shortcut(&self, id: &str, cx: &App) -> Option<String> {
        let def = self.actions.iter().find(|d| d.id == id)?;
        effective_combo(
            def,
            &self.settings.read(cx).settings(cx).keybindings.overrides,
            self.side,
        )
        .map(|combo| format_combo_for(&combo, self.side))
    }

    pub(super) fn bind_button(
        &self,
        button: Div,
        id: impl Into<ElementId>,
        label: String,
        shortcut: Option<String>,
        cx: &Context<Self>,
        activate: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + Clone + 'static,
    ) -> AnyElement {
        let tokens = self.tokens;
        let owner = cx.weak_entity();
        let accessible = activate.clone();
        button
            .id(id)
            .flex_none()
            .role(Role::Button)
            .aria_label(label.clone())
            .tooltip(move |_, cx| tooltip_view(tokens, label.clone(), shortcut.clone(), cx))
            .on_a11y_action(AccessibleAction::Click, move |_, w, cx| {
                let _ = owner.update(cx, |h, cx| accessible(h, w, cx));
            })
            .on_click(cx.listener(move |h, _, w, cx| {
                activate(h, w, cx);
                cx.stop_propagation();
            }))
            .into_any_element()
    }

    pub(super) fn toolbar_button(
        &self,
        action: Action,
        icon: LucideIcon,
        label: &'static str,
        size: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let t = &self.tokens;
        let shortcut = match action {
            Action::Palette => self.shortcut("app.commandPalette", cx),
            Action::Zen => self.shortcut("app.zenMode", cx),
            Action::Split(SplitDirection::Horizontal) => self.shortcut("split.horizontal", cx),
            Action::Split(SplitDirection::Vertical) => self.shortcut("split.vertical", cx),
            _ => None,
        };
        let button = icon_button(
            t,
            glyph(icon, t.metrics.sidebar_action_icon_size, t.ui.text_muted),
            IconButtonOptions::opaque_toolbar(size, ButtonRadius::Md),
        );
        self.bind_button(
            button,
            label,
            self.i18n.t(label),
            shortcut,
            cx,
            move |h, w, cx| h.action(action, w, cx),
        )
    }

    pub(super) fn titlebar(&self, window: &Window, cx: &Context<Self>) -> AnyElement {
        let t = self.tokens;
        let size = t.metrics.titlebar_height - 6.0;
        let action_padding = t.spacing.one / 2.0;
        let scheme = self
            .settings
            .read(cx)
            .settings(cx)
            .appearance
            .active_scheme(dark(window));
        let dark_scheme = scheme.is_some_and(oxideterm_settings::AppearanceScheme::is_dark);
        let actions_width = 3.0 * (size + 2.0 * action_padding);
        let available =
            f32::from(window.viewport_size().width) - 2.0 * (actions_width + t.spacing.two);
        let scope = self.scope_trigger(available, cx);
        let show_scope = scope.is_some();
        let actions = div()
            .flex_none()
            .flex()
            .items_center()
            .child(
                div()
                    .flex_none()
                    .px(px(action_padding))
                    .child(self.toolbar_button(
                        Action::Palette,
                        LucideIcon::Search,
                        Action::Palette.key(),
                        size,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(action_padding))
                    .child(self.toolbar_button(
                        Action::Zen,
                        LucideIcon::EyeOff,
                        Action::Zen.key(),
                        size,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex_none()
                    .px(px(action_padding))
                    .child(self.toolbar_button(
                        Action::Theme,
                        if dark_scheme {
                            LucideIcon::Moon
                        } else {
                            LucideIcon::Sun
                        },
                        match scheme {
                            None => "settings_view.appearance.configure_schemes",
                            Some(_) if dark_scheme => "sidebar.tooltips.switch_to_light",
                            Some(_) => "sidebar.tooltips.switch_to_dark",
                        },
                        size,
                        cx,
                    )),
            );

        // Match desktop's native titlebar: no top-left brand logo or wordmark,
        // keeping the top chrome clean and centered around workspace actions.
        div()
            .flex_none()
            .w_full()
            .h(px(t.metrics.titlebar_height))
            .flex()
            .flex_row()
            .items_center()
            .bg(self.chrome_fill(t.ui.shell_bg()))
            .border_b_1()
            .border_color(self.chrome_divider())
            .text_size(px(t.metrics.titlebar_label_font_size))
            .text_color(rgb(t.ui.text_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .px_2()
                    .gap(px(t.spacing.one))
                    .when_some(self.gateway_host.clone(), |bar, host| {
                        bar.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .rounded(px(t.radii.sm))
                                .bg(rgb(t.ui.shell_active_bg()))
                                .px_2()
                                .py(px(1.0))
                                .child(host),
                        )
                    })
                    .when(!self.demo && !self.ready, |bar| {
                        bar.child(self.i18n.t(if self.connecting {
                            "common.status_connecting"
                        } else {
                            "connections.state.disconnected"
                        }))
                    }),
            )
            .children(scope)
            .child(
                div()
                    .when(show_scope, |right| right.flex_1().min_w(px(actions_width)))
                    .flex()
                    .justify_end()
                    .child(actions),
            )
            .into_any_element()
    }

    pub(super) fn toggle_theme(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let settings = self.settings.read(cx).settings(cx);
        let system_dark = dark(w);
        match next_appearance_scheme(settings, system_dark) {
            Ok(scheme) => self.settings.update(cx, |s, cx| {
                s.edit_preferences(cx, |p| {
                    apply_appearance_mode(p, Some(scheme));
                })
            }),
            Err(e) => {
                let message = match e {
                    AppearanceSchemeError::Identical => {
                        self.i18n.t("settings_view.appearance.schemes_identical")
                    }
                    AppearanceSchemeError::Unavailable(scheme) => self
                        .i18n
                        .t("settings_view.appearance.scheme_unavailable")
                        .replace(
                            "{{scheme}}",
                            &self.i18n.t(if scheme.is_dark() {
                                "settings_view.appearance.system_dark"
                            } else {
                                "settings_view.appearance.system_light"
                            }),
                        ),
                    AppearanceSchemeError::Unassigned => {
                        self.i18n.t("settings_view.appearance.legacy_scheme_hint")
                    }
                };
                self.notifications_notice(message, cx);
                self.settings.update(cx, |s, cx| {
                    s.open_section(oxideterm_gpui_settings_view::SettingsTab::Appearance, cx)
                });
                self.action(Action::Settings, w, cx);
            }
        }
    }

    pub(super) fn toggle_zen(&mut self, cx: &mut Context<Self>) {
        let zen = !self.settings.read(cx).settings(cx).sidebar_ui.zen_mode;
        self.settings.update(cx, |s, cx| {
            s.edit_preferences(cx, |p| p.sidebar_ui.zen_mode = zen)
        });
        self.rails.set_zen_mode(zen, true, &self.tokens);
        self.zen_exit.reset();
        self.changed(cx);
    }

    pub(super) fn zen_hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        if hovered {
            self.zen_exit
                .reveal(self.settings.read(cx).settings(cx).sidebar_ui.zen_mode);
        } else if let Some(generation) = self.zen_exit.schedule_hide() {
            at_deadline(Instant::now() + zen::HIDE_DELAY, cx, move |h, _, cx| {
                if h.zen_exit.apply_hide(generation) {
                    cx.notify();
                }
            })
            .detach();
        }
    }

    pub(super) fn strip_actions(&self, cx: &Context<Self>) -> (Option<AnyElement>, f32) {
        // Match desktop tab strip: only render the exit-zen control here while
        // zen mode is active; normal mode shows only tabs and the `+` button.
        let zen = self.settings.read(cx).settings(cx).sidebar_ui.zen_mode;
        if !zen {
            return (None, 0.0);
        }
        let size = self.tokens.metrics.tabbar_height;
        (
            Some(self.toolbar_button(Action::Zen, LucideIcon::Eye, "zen_mode.exit", size, cx)),
            size,
        )
    }

    pub(crate) fn occupied_rail_width(&self, cx: &App) -> f32 {
        if self.settings.read(cx).settings(cx).sidebar_ui.zen_mode {
            return 0.;
        }
        let bar = self.tokens.metrics.activity_bar_width;
        let left = if self.rails.left.collapsed() {
            bar
        } else {
            bar + self.rails.left.panel_width(&self.tokens)
        };
        let right = if self.rails.right.collapsed() {
            bar
        } else {
            bar + self.rails.right.panel_width(&self.tokens)
        };
        left + right
    }

    fn welcome_available_width(&self, w: &Window, cx: &App) -> f32 {
        (f32::from(w.viewport_size().width) - self.occupied_rail_width(cx))
            .max(self.tokens.metrics.min_main_width)
    }

    pub(super) fn empty_workspace(&self, w: &Window, cx: &Context<Self>) -> AnyElement {
        let settings = self.settings.read(cx).settings(cx);
        let saved = &self.catalog_data.items;
        let mut recent: Vec<_> = saved
            .iter()
            .filter_map(|row| Some((row.last_used.as_deref()?, row)))
            .collect();
        recent.sort_by(|a, b| b.0.cmp(a.0).then_with(|| a.1.id().cmp(b.1.id())));
        let recent = recent.into_iter().map(|(_, row)| {
            let id = row.id();
            let kind = if crate::ble::is_ble_node(id) {
                WelcomeRecentKind::Ble
            } else if matches!(row.target, SessionManagerOpenTarget::StandaloneSftp(_)) {
                WelcomeRecentKind::Sftp
            } else {
                WelcomeRecentKind::Ssh
            };
            RecentConnection {
                element_id: Some(format!("welcome-recent-{id}").into()),
                target: id.to_owned(),
                name: row.name.clone(),
                subtitle: row.subtitle.clone(),
                kind,
            }
        });
        let available = |action| self.action_available(action, cx).then_some(action);
        WelcomePage {
            host: self,
            tokens: &self.tokens,
            i18n: &self.i18n,
            ui_font: None,
            mono_font: oxideterm_gpui_settings_view::components::settings_mono_font_family(
                settings,
            ),
            privacy_mode: false,
            saved_count: saved.len(),
            actions: WelcomeActions {
                new_connection: available(Action::NewConnection),
                terminal: available(Action::Terminal).map(|action| {
                    if self.demo {
                        TerminalLaunch::Local(action)
                    } else {
                        TerminalLaunch::Gateway(action)
                    }
                }),
                import: available(Action::ImportConnections)
                    .map(|action| (action, "settings_view.connections.ssh_config.pick_file")),
                session_manager: available(Action::Catalog),
                cloud_sync: available(Action::CloudSync)
                    .map(|action| (action, "plugin.cloud_sync.browser_preview")),
                bluetooth: available(Action::Ble),
            },
        }
        .render(
            self.welcome_available_width(w, cx),
            self.window_wallpaper().is_some(),
            BrandIcon::Padded {
                source: crate::icon::app_icon_source(settings.appearance.app_icon),
                scale: crate::icon::APP_ICON_CANVAS_TO_SQUIRCLE_SCALE,
            },
            recent,
            cx,
        )
    }
}

impl WelcomeHost for Workspace {
    type Action = Action;
    type Target = String;

    fn open_welcome_recent_target(
        &mut self,
        target: &String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.connect_catalog_item(target, window, cx);
    }

    fn run_welcome_action(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        self.action(action, window, cx);
    }

    fn bind_welcome_action(
        &self,
        element: Div,
        title_key: &str,
        description: String,
        action: Action,
        cx: &Context<Self>,
    ) -> AnyElement {
        let group = if matches!(action, Action::NewConnection | Action::Terminal) {
            "primary"
        } else {
            "utility"
        };
        self.bind_button(
            element,
            SharedString::from(format!("welcome-{group}-{title_key}")),
            description,
            None,
            cx,
            move |host, window, cx| host.run_welcome_action(action, window, cx),
        )
    }

    fn welcome_shortcut(&self, id: &str, cx: &App) -> Option<String> {
        self.shortcut(id, cx)
    }
}
