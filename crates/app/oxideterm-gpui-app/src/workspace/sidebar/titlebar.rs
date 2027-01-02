use super::*;
use oxideterm_gpui_shell::chrome::{readable_color, titlebar_button_hover};
use oxideterm_gpui_shell::titlebar::{
    TitlebarAction, TitlebarButton, TitlebarStyle, WorkspaceTitlebar,
};

const TITLEBAR_CONTROL_ICON_SIZE: f32 = 12.0;
const TITLEBAR_CONTROL_WIDTH: f32 = 46.0;

pub(in crate::workspace) fn client_titlebar_button_layout(cx: &App) -> gpui::WindowButtonLayout {
    #[cfg(target_os = "linux")]
    {
        return cx
            .button_layout()
            .unwrap_or_else(gpui::WindowButtonLayout::linux_default);
    }

    #[cfg(not(target_os = "linux"))]
    {
        let _ = cx;
        gpui::WindowButtonLayout {
            left: [None; gpui::MAX_BUTTONS_PER_SIDE],
            right: [
                Some(gpui::WindowButton::Minimize),
                Some(gpui::WindowButton::Maximize),
                Some(gpui::WindowButton::Close),
            ],
        }
    }
}

fn window_button_supported(button: gpui::WindowButton, controls: gpui::WindowControls) -> bool {
    match button {
        gpui::WindowButton::Minimize => controls.minimize,
        gpui::WindowButton::Maximize => controls.maximize,
        gpui::WindowButton::Close => true,
    }
}

fn visible_window_buttons(
    buttons: [Option<gpui::WindowButton>; gpui::MAX_BUTTONS_PER_SIDE],
    controls: gpui::WindowControls,
) -> impl Iterator<Item = gpui::WindowButton> {
    buttons
        .into_iter()
        .flatten()
        .filter(move |button| window_button_supported(*button, controls))
}

fn activate_client_titlebar_control(
    control_area: gpui::WindowControlArea,
    window: &mut Window,
    cx: &mut App,
) {
    match control_area {
        gpui::WindowControlArea::Min => window.minimize_window(),
        gpui::WindowControlArea::Max => {
            if window.is_fullscreen() {
                window.toggle_fullscreen();
            } else {
                window.zoom_window();
            }
        }
        gpui::WindowControlArea::Close => {
            // The close guard updates the same workspace leased by the button listener.
            window.defer(cx, |window, cx| window.request_close(cx));
        }
        gpui::WindowControlArea::Drag => {}
    }
}

pub(in crate::workspace) fn handle_window_drag_mouse_down(
    event: &MouseDownEvent,
    window: &Window,
) -> bool {
    if event.click_count == 2 {
        if cfg!(target_os = "macos") {
            // AppKit applies the user's configured titlebar double-click action.
            window.titlebar_double_click();
            return true;
        }
        if cfg!(target_os = "linux") && window.window_controls().maximize && window.is_resizable() {
            window.zoom_window();
            return true;
        }
    }

    window.start_window_move();
    false
}

fn window_titlebar_visibility(
    is_linux: bool,
    is_fullscreen: bool,
    decorations: gpui::Decorations,
    show_window_titlebar: bool,
    use_system_titlebar: bool,
) -> bool {
    // On Linux, server-decorated windows (e.g. DDE/UOS, XFCE, or Wayland SSD
    // compositors) already provide a native titlebar; hide client chrome to
    // avoid stacked double titlebars and duplicate caption buttons. When the
    // user requests a system titlebar on a compositor that falls back to Client
    // (such as GNOME Wayland), keep the built-in titlebar visible as fallback.
    !is_fullscreen
        && (!is_linux
            || ((show_window_titlebar || use_system_titlebar)
                && matches!(decorations, gpui::Decorations::Client { .. })))
}

#[derive(Clone, Copy)]
pub(in crate::workspace) enum ClientTitlebarIcon {
    Minimize,
    Maximize,
    Restore,
    Close,
}

impl ClientTitlebarIcon {
    fn for_button(button: gpui::WindowButton, is_maximized: bool) -> Self {
        match button {
            gpui::WindowButton::Minimize => Self::Minimize,
            gpui::WindowButton::Maximize if is_maximized => Self::Restore,
            gpui::WindowButton::Maximize => Self::Maximize,
            gpui::WindowButton::Close => Self::Close,
        }
    }

    fn path(self) -> &'static str {
        match self {
            Self::Minimize => "window-controls/minimize.svg",
            Self::Maximize => "window-controls/maximize.svg",
            Self::Restore => "window-controls/restore.svg",
            Self::Close => "window-controls/close.svg",
        }
    }

    fn ids(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Minimize => (
                "titlebar-control-minimize",
                "titlebar-control-minimize-icon",
                "titlebar-control-minimize-group",
            ),
            Self::Maximize => (
                "titlebar-control-maximize",
                "titlebar-control-maximize-icon",
                "titlebar-control-maximize-group",
            ),
            Self::Restore => (
                "titlebar-control-restore",
                "titlebar-control-restore-icon",
                "titlebar-control-restore-group",
            ),
            Self::Close => (
                "titlebar-control-close",
                "titlebar-control-close-icon",
                "titlebar-control-close-group",
            ),
        }
    }

    fn accessibility_key(self) -> &'static str {
        match self {
            Self::Minimize => "common.window_controls.minimize",
            Self::Maximize => "common.window_controls.maximize",
            Self::Restore => "common.window_controls.restore",
            Self::Close => "common.window_controls.close",
        }
    }
}

impl WorkspaceApp {
    pub(in crate::workspace) fn window_titlebar_visible(&self, window: &Window) -> bool {
        !self.settings_store.settings().sidebar_ui.zen_mode
            && (window.is_fullscreen() || self.window_titlebar_controls_visible(window))
    }

    pub(in crate::workspace) fn window_titlebar_controls_visible(&self, window: &Window) -> bool {
        let appearance = &self.settings_store.settings().appearance;
        window_titlebar_visibility(
            cfg!(target_os = "linux"),
            window.is_fullscreen(),
            window.window_decorations(),
            appearance.show_window_titlebar,
            appearance.use_system_titlebar,
        )
    }

    pub(in crate::workspace) fn window_titlebar_height(&self, window: &Window) -> f32 {
        if self.window_titlebar_visible(window) {
            self.tokens.metrics.titlebar_height
        } else {
            0.0
        }
    }

    pub(in crate::workspace) fn render_window_drag_region(
        &self,
        element_id: impl Into<gpui::ElementId>,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let element_id = element_id.into();
        let debug_id = element_id.clone();
        div()
            .id(element_id)
            .debug_selector(move || debug_id.to_string())
            .flex_1()
            .h_full()
            .min_w(px(0.0))
            // Keep window dragging limited to inert top-chrome filler. Caption
            // buttons, tabs, resize handles, terminal content, and input fields
            // must stay outside or normal app interaction will be stolen.
            .window_control_area(gpui::WindowControlArea::Drag)
            // Drag-only chrome can be empty or text-only, so force a concrete
            // mouse hitbox for client-decoration hit testing on every platform.
            .occlude()
            // Windows consumes this through non-client HTCAPTION handling. A
            // handled GPUI mouse-down would suppress the native move operation.
            .when(!cfg!(target_os = "windows"), |region| {
                region.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_this, event, window, cx| {
                        handle_window_drag_mouse_down(event, window);
                        cx.stop_propagation();
                    }),
                )
            })
    }

    pub(in crate::workspace) fn render_window_drag_content_region(
        &self,
        element_id: impl Into<gpui::ElementId>,
        content: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .id(element_id)
            .h_full()
            .flex_1()
            .min_w(px(0.0))
            .flex()
            .flex_row()
            .items_center()
            // Only use this for non-interactive top-chrome title content. Do not
            // wrap buttons, tabs, resize handles, terminal content, or inputs.
            .window_control_area(gpui::WindowControlArea::Drag)
            .occlude()
            // Windows titlebar movement is owned by HTCAPTION; keep the manual
            // compositor move path for platforms where GPUI exposes it.
            .when(!cfg!(target_os = "windows"), |region| {
                region.on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_this, event, window, cx| {
                        handle_window_drag_mouse_down(event, window);
                        cx.stop_propagation();
                    }),
                )
            })
            .when(
                !self.settings_store.settings().sidebar_ui.zen_mode,
                |region| {
                    region.on_mouse_down(
                        MouseButton::Right,
                        Self::sidebar_placement_menu_listener(cx),
                    )
                },
            )
            .child(content)
            .into_any_element()
    }

    pub(in crate::workspace) fn render_locked_title_bar(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let text_color = readable_color(theme.bg, theme.text_muted, theme.text);
        let button_layout = client_titlebar_button_layout(cx);
        let supported_controls = window.window_controls();
        let show_client_controls = cfg!(any(target_os = "windows", target_os = "linux"))
            && self.window_titlebar_controls_visible(window);
        let show_native_controls = cfg!(target_os = "macos") && !window.is_fullscreen();

        // Locked state hides all workspace chrome (tabs, command palette, zen, theme toggle)
        // while keeping native/client window controls and the drag strip functional.
        div()
            .w_full()
            .h(px(self.tokens.metrics.titlebar_height))
            .flex()
            .flex_row()
            .items_center()
            .bg(rgb(theme.bg))
            .when(show_native_controls, |bar| {
                bar.child(div().w(px(72.0)).h_full().flex_none())
            })
            .when(show_client_controls && cfg!(target_os = "linux"), |bar| {
                bar.child(self.render_client_titlebar_controls(
                    button_layout.left,
                    supported_controls,
                    theme.bg,
                    text_color,
                    window.is_maximized(),
                    cx,
                ))
            })
            .child(self.render_window_drag_region("app-lock-titlebar-drag", cx))
            .when(show_client_controls, |bar| {
                bar.child(self.render_client_titlebar_controls(
                    button_layout.right,
                    supported_controls,
                    theme.bg,
                    text_color,
                    window.is_maximized(),
                    cx,
                ))
            })
            .into_any_element()
    }

    pub(in crate::workspace) fn render_title_bar(
        &self,
        window: &mut Window,
        env: &ShellEnvironment,
        center_tabs: Option<AnyElement>,
        cx: &mut Context<Self>,
    ) -> (AnyElement, bool) {
        let theme = self.tokens.ui;
        // Keep the native drag bar merged with peripheral workspace chrome so
        // light palettes frame the center canvas cleanly without a top seam.
        let titlebar_bg = theme.shell_bg();
        let style = TitlebarStyle::new(&self.tokens);
        let text_color = style.text;
        let button_layout = client_titlebar_button_layout(cx);
        let supported_controls = window.window_controls();
        let show_client_controls = cfg!(any(target_os = "windows", target_os = "linux"))
            && self.window_titlebar_controls_visible(window);
        let show_native_controls = cfg!(target_os = "macos") && !window.is_fullscreen();
        // On split Linux layouts keep workspace actions away from the close button.
        let actions_on_left = cfg!(target_os = "windows")
            || (cfg!(target_os = "linux")
                && (button_layout
                    .right
                    .contains(&Some(gpui::WindowButton::Close))
                    || button_layout.left.iter().all(Option::is_none)));

        let left_controls = if show_native_controls {
            Some((
                72.0,
                div().w(px(72.0)).h_full().flex_none().into_any_element(),
            ))
        } else if show_client_controls && cfg!(target_os = "linux") {
            Some((
                visible_window_buttons(button_layout.left, supported_controls).count() as f32
                    * TITLEBAR_CONTROL_WIDTH,
                self.render_client_titlebar_controls(
                    button_layout.left,
                    supported_controls,
                    titlebar_bg,
                    text_color,
                    window.is_maximized(),
                    cx,
                ),
            ))
        } else {
            None
        };
        let right_controls = show_client_controls.then(|| {
            (
                visible_window_buttons(button_layout.right, supported_controls).count() as f32
                    * TITLEBAR_CONTROL_WIDTH,
                self.render_client_titlebar_controls(
                    button_layout.right,
                    supported_controls,
                    titlebar_bg,
                    text_color,
                    window.is_maximized(),
                    cx,
                ),
            )
        });
        let scheme = self
            .settings_store
            .settings()
            .appearance
            .active_scheme(self.system_dark);
        let disclaimer_locked = self.onboarding_disclaimer_locked();
        let background_count = self.background_task_count(cx);
        let tasks = self.titlebar_background_tasks(style, background_count, disclaimer_locked, cx);
        let privacy_indicator = self.titlebar_privacy_indicator(style, disclaimer_locked, cx);
        let center_tabs_leading_align = (center_tabs.is_some()
            && !env.swap_sidebars
            && !env.zen_mode
            && !self.rails.left.collapsed()
            && !self.rails.left.floating())
        .then(|| {
            self.rails.left.occupied_width(&self.tokens) + oxideterm_gpui_shell::MODERN_SHEET_GUTTER
        });
        let viewport_width = f32::from(window.viewport_size().width);
        let titlebar = WorkspaceTitlebar {
            style,
            background: self.workspace_chrome_background(titlebar_bg),
            divider: self.workspace_chrome_divider(),
            // The docked titlebar has no GPUI content behind it (OS vibrancy or
            // already-blurred wallpaper sits underneath).
            blur: None,
            actions_on_left,
            dark_scheme: scheme.map(oxideterm_settings::AppearanceScheme::is_dark),
            left_controls,
            right_controls,
            left_fill: self
                .render_window_drag_region("workspace-titlebar-drag-left", cx)
                .into_any_element(),
            right_fill: self
                .render_window_drag_region("workspace-titlebar-drag-right", cx)
                .into_any_element(),
            center_tabs,
            center_tabs_leading_align,
            background_tasks: Some((background_count, tasks)),
            privacy_indicator,
            floating_toggle: Some(self.rails.titlebar_floating_button(style, env, cx)),
            sidebar_toggles: self.rails.titlebar_toggles(style, env, cx),
        };
        let leading_tabs_aligned = titlebar.leading_tabs_aligned(&self.tokens, viewport_width);
        let element = titlebar
            .render(
                &self.tokens,
                viewport_width,
                |width, text, hover| self.render_tab_scope_trigger(width, text, hover, cx),
                |wrapper, button| self.bind_titlebar_action(wrapper, button, disclaimer_locked, cx),
            )
            .when(
                cfg!(target_os = "linux") && supported_controls.window_menu,
                |bar| {
                    bar.on_mouse_down(MouseButton::Right, |event, window, cx| {
                        window.show_window_menu(event.position);
                        cx.stop_propagation();
                    })
                },
            )
            .into_any_element();
        (element, leading_tabs_aligned)
    }

    fn run_titlebar_action(
        &mut self,
        action: TitlebarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            TitlebarAction::Palette => self.open_command_palette(window, cx),
            TitlebarAction::Zen => self.toggle_zen_mode(cx),
            TitlebarAction::Theme => self.toggle_titlebar_theme(cx),
        }
    }

    fn bind_titlebar_action(
        &self,
        wrapper: gpui::Div,
        button: TitlebarButton,
        locked: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let label = self.i18n.t_ref(button.label_key);
        let tooltip = button
            .shortcut
            .and_then(|key| {
                tabs::effective_shortcut_label(
                    key,
                    &self.settings_store.settings().keybindings.overrides,
                )
            })
            .map_or_else(
                || label.to_owned(),
                |shortcut| format!("{label} ({shortcut})"),
            );
        let action = button.action;
        let disabled =
            locked || (matches!(action, TitlebarAction::Theme) && self.theme_transition.is_some());
        let workspace = cx.weak_entity();
        wrapper
            .id(button.id)
            .role(gpui::Role::Button)
            .aria_label(label)
            .on_a11y_action(gpui::AccessibleAction::Click, move |_, window, cx| {
                let _ =
                    workspace.update(cx, |this, cx| this.run_titlebar_action(action, window, cx));
            })
            .child(self.workspace_tooltip_icon_button(
                button.icon,
                button.icon_size,
                button.color,
                IconButtonOptions {
                    disabled,
                    ..button.options
                },
                tooltip.clone(),
                button.tooltip_id,
                true,
                cx.listener(move |this, _, window, cx| {
                    this.clear_workspace_tooltip(&tooltip, cx);
                    this.run_titlebar_action(action, window, cx);
                    cx.stop_propagation();
                }),
                cx.entity(),
            ))
            .into_any_element()
    }

    fn titlebar_privacy_indicator(
        &self,
        style: TitlebarStyle,
        disclaimer_locked: bool,
        cx: &Context<Self>,
    ) -> Option<(f32, AnyElement)> {
        let capture_protected = self
            .settings_store
            .settings()
            .privacy
            .screen_capture_protection;
        if !self.privacy_mode && !self.privacy_curtain && !capture_protected {
            return None;
        }
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let (icon, label_key) = if self.privacy_curtain {
            (LucideIcon::EyeOff, "privacy.badge.curtain")
        } else if self.privacy_mode {
            (LucideIcon::EyeOff, "privacy.badge.privacy")
        } else {
            (LucideIcon::Shield, "privacy.badge.capture_protected")
        };
        let label = self.i18n.t_ref(label_key);
        let tooltip = self.i18n.t_ref("privacy.badge.tooltip");
        let tone_color = if self.privacy_curtain || capture_protected {
            theme.warning
        } else {
            theme.accent
        };
        let pill_bg = rgba((tone_color << 8) | if theme.is_light() { 0x1c } else { 0x26 });
        let pill_hover = rgba((tone_color << 8) | if theme.is_light() { 0x2a } else { 0x38 });
        let pill_border = rgba((tone_color << 8) | if theme.is_light() { 0x48 } else { 0x5c });
        let chevron_color = rgba((tone_color << 8) | 0xb8);
        let menu_open = matches!(
            self.chrome_menu,
            Some((ChromeMenuAction::PrivacyControls, _))
        );
        let estimated_width = (label.chars().count() as f32 * 6.8 + 48.0).clamp(74.0, 168.0);
        let menu_y = px(self.tokens.metrics.titlebar_height + 4.0);
        let workspace = cx.entity();
        let toggle_menu = move |this: &mut Self, event: &MouseDownEvent, cx: &mut Context<Self>| {
            if disclaimer_locked {
                return;
            }
            this.clear_workspace_tooltip("titlebar-privacy-indicator", cx);
            if matches!(
                this.chrome_menu,
                Some((ChromeMenuAction::PrivacyControls, _))
            ) {
                this.chrome_menu = None;
            } else {
                this.chrome_menu = Some((
                    ChromeMenuAction::PrivacyControls,
                    gpui::point(event.position.x, menu_y),
                ));
            }
            cx.stop_propagation();
            cx.notify();
        };
        let element = div()
            .id("titlebar-privacy-indicator")
            .flex_none()
            .flex()
            .items_center()
            .px(px(style.button_padding))
            .child(
                div()
                    .id("titlebar-privacy-pill")
                    .h(px(22.0))
                    .px(px(8.0))
                    .when_else(
                        modern,
                        |pill| pill.rounded_full(),
                        |pill| pill.rounded(px(self.tokens.radii.sm)),
                    )
                    .border_1()
                    .border_color(pill_border)
                    .bg(if menu_open { pill_hover } else { pill_bg })
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .text_size(px(11.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(tone_color))
                    .when(!disclaimer_locked, |pill| {
                        pill.cursor_pointer().hover(move |s| s.bg(pill_hover))
                    })
                    .when(disclaimer_locked, |pill| pill.opacity(0.42))
                    .role(gpui::Role::Button)
                    .aria_label(label)
                    .aria_expanded(menu_open)
                    .on_hover(move |hovered, window, cx| {
                        let pos = window.mouse_position();
                        workspace.update(cx, |this, cx| {
                            let privacy_menu_open = matches!(
                                this.chrome_menu,
                                Some((ChromeMenuAction::PrivacyControls, _))
                            );
                            if *hovered && !privacy_menu_open {
                                this.queue_workspace_tooltip(
                                    "titlebar-privacy-indicator",
                                    tooltip,
                                    f32::from(pos.x),
                                    f32::from(pos.y),
                                    cx,
                                );
                            } else {
                                this.clear_workspace_tooltip("titlebar-privacy-indicator", cx);
                            }
                        });
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                            toggle_menu(this, event, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, _window, cx| {
                            toggle_menu(this, event, cx);
                        }),
                    )
                    .child(Self::render_lucide_icon(icon, 12.0, rgb(tone_color)))
                    .child(label)
                    .child(Self::render_lucide_icon(
                        LucideIcon::ChevronDown,
                        11.0,
                        chevron_color,
                    )),
            )
            .into_any_element();
        Some((estimated_width + style.button_padding * 2.0, element))
    }

    fn titlebar_background_tasks(
        &self,
        style: TitlebarStyle,
        background_count: usize,
        disclaimer_locked: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        oxideterm_gpui_ui::motion::inline_presence(
            &self.tokens,
            "titlebar-background-tasks-presence",
            background_count > 0,
            (background_count > 0).then(|| {
                let background_count_label = background_count.to_string();
                let background_label = self.i18n.t_with(
                    "sidebar.background_tasks.summary",
                    &[("count", &background_count_label)],
                );
                let background_workspace = cx.entity().downgrade();
                div()
                    .id("titlebar-background-tasks-button")
                    .flex_none()
                    .flex()
                    .items_center()
                    .px(px(style.button_padding))
                    .role(gpui::Role::Button)
                    .aria_label(background_label.clone())
                    .when(!disclaimer_locked, |el| el.cursor_pointer())
                    .when(disclaimer_locked, |el| el.opacity(0.42))
                    .on_a11y_action(gpui::AccessibleAction::Click, move |_, window, cx| {
                        let _ = background_workspace.update(cx, |this, cx| {
                            this.open_background_task_picker(window, cx);
                        });
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.open_background_task_picker(window, cx);
                            cx.stop_propagation();
                        }),
                    )
                    .child(self.workspace_tooltip_icon_button(
                        LucideIcon::ListChecks,
                        self.tokens.metrics.sidebar_action_icon_size,
                        rgb(style.text),
                        IconButtonOptions {
                            disabled: disclaimer_locked,
                            ..IconButtonOptions::opaque_toolbar(style.button_size, ButtonRadius::Md)
                        },
                        background_label.clone(),
                        "titlebar-background-tasks",
                        true,
                        cx.listener(move |this, _, window, cx| {
                            this.clear_workspace_tooltip(&background_label, cx);
                            this.open_background_task_picker(window, cx);
                            cx.stop_propagation();
                        }),
                        cx.entity(),
                    ))
                    .child(oxideterm_gpui_ui::motion::status_crossfade(
                        &self.tokens,
                        "titlebar-background-tasks-count",
                        background_count_label,
                        |label| div().child(label.clone()).into_any_element(),
                    ))
                    .into_any_element()
            }),
        )
        .into_any_element()
    }

    pub(in crate::workspace) fn render_client_titlebar_controls(
        &self,
        buttons: [Option<gpui::WindowButton>; gpui::MAX_BUTTONS_PER_SIDE],
        supported_controls: gpui::WindowControls,
        titlebar_bg: u32,
        text_color: u32,
        is_maximized: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        div()
            .h_full()
            .flex_none()
            .flex()
            .flex_row()
            .children(
                visible_window_buttons(buttons, supported_controls).map(|button| {
                    let icon = ClientTitlebarIcon::for_button(button, is_maximized);
                    let (control_area, hover_bg, hover_text_color) = match button {
                        gpui::WindowButton::Minimize => (
                            gpui::WindowControlArea::Min,
                            titlebar_button_hover(titlebar_bg),
                            text_color,
                        ),
                        gpui::WindowButton::Maximize => (
                            gpui::WindowControlArea::Max,
                            titlebar_button_hover(titlebar_bg),
                            text_color,
                        ),
                        gpui::WindowButton::Close => {
                            (gpui::WindowControlArea::Close, 0xc42b1c, 0xffffff)
                        }
                    };
                    self.client_titlebar_button(
                        icon,
                        control_area,
                        hover_bg,
                        text_color,
                        hover_text_color,
                        cx,
                    )
                }),
            )
            .into_any_element()
    }

    pub(in crate::workspace) fn client_titlebar_button(
        &self,
        icon: ClientTitlebarIcon,
        control_area: gpui::WindowControlArea,
        hover_bg: u32,
        text_color: u32,
        hover_text_color: u32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let use_native_caption_hit_test = cfg!(target_os = "windows");
        let (button_id, icon_id, group_id) = icon.ids();
        let accessibility_label = self.i18n.t_ref(icon.accessibility_key());
        let pressed_bg = mix_rgb(hover_bg, 0x000000, 0.18);

        div()
            .group(group_id)
            .id(button_id)
            .role(gpui::Role::Button)
            .aria_label(accessibility_label)
            .occlude()
            .w(px(TITLEBAR_CONTROL_WIDTH))
            .h_full()
            .flex()
            .items_center()
            .justify_center()
            .text_color(rgb(text_color))
            // The close icon stays theme-readable at rest and turns white
            // only against its destructive hover background.
            .hover(move |button| button.bg(rgb(hover_bg)).text_color(rgb(hover_text_color)))
            .active(move |button| button.bg(rgb(pressed_bg)).text_color(rgb(hover_text_color)))
            // Native Windows caption hit testing routes pointer movement through
            // WM_NCMOUSEMOVE. Force a view refresh so moving directly from one
            // caption button to the next cannot leave the previous hover paint.
            .when(use_native_caption_hit_test, |button| {
                button.on_mouse_move(cx.listener(|_this, _event, _window, cx| cx.notify()))
            })
            // Windows owns caption buttons through non-client HT* hit testing;
            // stopping the GPUI mouse event would prevent minimize/restore.
            .when(use_native_caption_hit_test, |button| {
                button.window_control_area(control_area).on_a11y_action(
                    gpui::AccessibleAction::Click,
                    move |_data, window, cx| {
                        activate_client_titlebar_control(control_area, window, cx);
                    },
                )
            })
            // Keep a GPUI fallback for platforms where titlebar buttons are
            // rendered client-side without native caption hit testing.
            .when(!use_native_caption_hit_test, |button| {
                button.on_click(cx.listener(move |_this, _event, window, cx| {
                    activate_client_titlebar_control(control_area, window, cx);
                    cx.stop_propagation();
                }))
            })
            .child(
                svg()
                    .path(icon.path())
                    .size(px(TITLEBAR_CONTROL_ICON_SIZE))
                    .text_color(rgb(text_color))
                    .group_hover(group_id, move |icon| icon.text_color(rgb(hover_text_color)))
                    .id(icon_id),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, rc::Rc};

    struct CloseGuardView {
        allow_close: bool,
        requests: Rc<Cell<usize>>,
    }

    impl gpui::Render for CloseGuardView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    #[test]
    fn linux_server_decorations_suppress_client_titlebar() {
        let client = gpui::Decorations::Client {
            tiling: gpui::Tiling::default(),
        };
        let server = gpui::Decorations::Server;
        for (is_linux, is_fullscreen, decorations, show_setting, system_titlebar, expected) in [
            (true, false, client, true, false, true),
            (true, false, server, true, false, false),
            (true, false, server, true, true, false),
            (true, false, client, false, false, false),
            (true, false, client, false, true, true),
            (true, true, client, true, false, false),
            (false, false, server, false, false, true),
            (false, true, server, true, false, false),
        ] {
            assert_eq!(
                window_titlebar_visibility(
                    is_linux,
                    is_fullscreen,
                    decorations,
                    show_setting,
                    system_titlebar,
                ),
                expected,
                "is_linux={is_linux} fullscreen={is_fullscreen} decorations={decorations:?} show={show_setting} system={system_titlebar}"
            );
        }
    }

    #[gpui::test]
    fn client_close_waits_for_owner_update_and_honors_the_close_guard(
        cx: &mut gpui::TestAppContext,
    ) {
        let requests = Rc::new(Cell::new(0));
        let view_requests = requests.clone();
        let handle = cx.add_window(move |window, cx| {
            let owner: gpui::Entity<CloseGuardView> = cx.entity();
            window.on_window_should_close(cx, move |_, cx| {
                owner.update(cx, |owner, _| {
                    owner.requests.set(owner.requests.get() + 1);
                    owner.allow_close
                })
            });
            CloseGuardView {
                allow_close: false,
                requests: view_requests,
            }
        });
        handle
            .update(cx, |_, window, cx| {
                activate_client_titlebar_control(gpui::WindowControlArea::Close, window, cx);
                assert_eq!(
                    requests.get(),
                    0,
                    "close guard must run after the owner update"
                );
            })
            .unwrap();
        cx.run_until_parked();
        assert_eq!(requests.get(), 1);
        handle
            .update(cx, |owner, window, cx| {
                owner.allow_close = true;
                activate_client_titlebar_control(gpui::WindowControlArea::Close, window, cx);
                assert_eq!(requests.get(), 1);
            })
            .unwrap();
        cx.run_until_parked();
        assert_eq!(requests.get(), 2);
        assert!(cx.read(|cx| {
            cx.windows()
                .iter()
                .all(|window| window.window_id() != handle.window_id())
        }));
    }
}
