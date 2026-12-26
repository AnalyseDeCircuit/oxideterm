// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{
    GraphicsInput, GraphicsLaunchMode, GraphicsStatus, GraphicsWorkspaceEntity,
    canvas::graphics_vnc_canvas,
};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    button::{
        ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, ToolbarButtonOptions, button_with,
    },
    icons::LucideIcon,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use oxideterm_wsl_graphics::{
    GraphicsSessionMode, WSL_GRAPHICS_UNAVAILABLE, WslDistro, WslGraphicsSession, WslgStatus,
};

const GRAPHICS_SELECTOR_MAX_W: f32 = 384.0; // Tauri max-w-sm.
const GRAPHICS_SELECTOR_PADDING_X: f32 = 24.0; // Tauri px-6.
const GRAPHICS_SELECTOR_GAP: f32 = 16.0; // Tauri gap-4.
const GRAPHICS_WARNING_PADDING_X: f32 = 12.0; // Tauri px-3.
const GRAPHICS_WARNING_PADDING_Y: f32 = 10.0; // Tauri py-2.5.
const GRAPHICS_DISTRO_ROW_PADDING_X: f32 = 16.0; // Tauri px-4.
const GRAPHICS_DISTRO_ROW_PADDING_Y: f32 = 12.0; // Tauri py-3.
const GRAPHICS_DISTRO_ROW_GAP: f32 = 12.0; // Tauri gap-3.
const GRAPHICS_BADGE_TEXT_SIZE: f32 = 11.0; // Tauri text-xs.
const GRAPHICS_DOT_SIZE: f32 = 6.0; // Tauri w-1.5 h-1.5.
const GRAPHICS_TOOLBAR_TOP: f32 = 16.0; // Tauri top-4.
const GRAPHICS_TOOLBAR_PADDING_X: f32 = 12.0; // Tauri px-3.
const GRAPHICS_TOOLBAR_PADDING_Y: f32 = 8.0; // Tauri py-2.
const GRAPHICS_TOOLBAR_GAP: f32 = 8.0; // Tauri gap-2.
const GRAPHICS_STATUS_OVERLAY_BOTTOM: f32 = 16.0; // Tauri bottom-4.
const GRAPHICS_STATUS_OVERLAY_PADDING_X: f32 = 16.0; // Tauri px-4.
const GRAPHICS_STATUS_OVERLAY_PADDING_Y: f32 = 12.0; // Tauri py-3.
const GRAPHICS_COMMON_APP_COL_GAP: f32 = 8.0; // Tauri gap-2.
const GRAPHICS_AMBER_500: u32 = 0xf59e0b; // Tauri amber-500.
const GRAPHICS_GREEN_500: u32 = 0x22c55e; // Tauri green-500.
const GRAPHICS_RED_400: u32 = 0xf87171; // Tauri red-400.
const GRAPHICS_RED_500: u32 = 0xef4444; // Tauri destructive.
const GRAPHICS_ALPHA_10: u32 = 0x1a; // Tailwind /10.
const GRAPHICS_ALPHA_20: u32 = 0x33; // Tailwind /20.
const GRAPHICS_ALPHA_50: u32 = 0x80; // Tailwind /50.
const GRAPHICS_ALPHA_90: u32 = 0xe6; // Tailwind /90.
const COMMON_APPS: &[(&str, &str)] = &[
    ("gedit", "gedit"),
    ("Firefox", "firefox"),
    ("Nautilus", "nautilus"),
    ("VS Code", "code"),
    ("xterm", "xterm"),
    ("GIMP", "gimp"),
];

pub struct GraphicsAppearance {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub has_background: bool,
    pub diagnostics: String,
}

pub trait GraphicsHost {
    fn appearance(&self, selector: bool, cx: &App) -> Option<GraphicsAppearance>;
    fn command_input(&self, cx: &mut App) -> AnyElement;
}

pub struct GraphicsSurfaceView {
    graphics: Entity<GraphicsWorkspaceEntity>,
    host: Box<dyn GraphicsHost>,
    _observation: Subscription,
}

impl GraphicsSurfaceView {
    pub fn new(
        graphics: Entity<GraphicsWorkspaceEntity>,
        host: impl GraphicsHost + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let observation = cx.observe(&graphics, |_, _, cx| cx.notify());
        Self {
            graphics,
            host: Box::new(host),
            _observation: observation,
        }
    }
}

impl Render for GraphicsSurfaceView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.graphics.update(cx, |graphics, cx| {
            graphics.set_surface_visible(window.is_visible() && !window.is_minimized(), cx)
        });
        let graphics = self.graphics.read(cx);
        let selector = graphics.session.is_none() && graphics.status == GraphicsStatus::Idle;
        let Some(appearance) = self.host.appearance(selector, cx) else {
            return div().into_any_element();
        };
        let tokens = appearance.tokens;
        let chrome = GraphicsChrome {
            tokens,
            i18n: appearance.i18n,
            has_background: appearance.has_background,
            graphics: &self.graphics,
            host: self.host.as_ref(),
        };
        if selector {
            return chrome.render_graphics_distro_selector(cx);
        }
        self.graphics
            .update(cx, |graphics, _| graphics.ensure_vnc_worker());
        let graphics = self.graphics.read(cx);
        let canvas = graphics_vnc_canvas(
            graphics.vnc_size,
            graphics.vnc_render_image.clone(),
            graphics.vnc_geometry.clone(),
            0x000000,
        );
        let show_status = graphics.status != GraphicsStatus::Active
            || graphics.error.is_some()
            || graphics.session.is_none();
        let toolbar = chrome.render_graphics_toolbar(window, cx);
        let status = show_status.then(|| chrome.render_graphics_status_overlay(cx));
        let mut viewer = div().size_full().child(canvas);
        for button in [MouseButton::Left, MouseButton::Right, MouseButton::Middle] {
            viewer = viewer
                .on_mouse_down(
                    button,
                    cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                        this.graphics.update(cx, |graphics, _| {
                            graphics.send_vnc_pointer(event.position, Some((button, true)));
                        });
                        cx.stop_propagation();
                    }),
                )
                .on_mouse_up(
                    button,
                    cx.listener(move |this, event: &MouseUpEvent, _, cx| {
                        this.graphics.update(cx, |graphics, _| {
                            graphics.send_vnc_pointer(event.position, Some((button, false)));
                        });
                        cx.stop_propagation();
                    }),
                );
        }

        let theme = tokens.ui;
        div()
            .size_full()
            .relative()
            .overflow_hidden()
            .bg(rgb(0x000000))
            .child(
                viewer
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                        this.graphics.update(cx, |graphics, _| {
                            graphics.send_vnc_pointer(event.position, None)
                        });
                        cx.stop_propagation();
                    }))
                    .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| {
                        this.graphics.update(cx, |graphics, _| {
                            graphics.send_vnc_scroll(event.position, &event.delta)
                        });
                        cx.stop_propagation();
                    })),
            )
            .child(toolbar)
            .children(status)
            .child(
                div()
                    .absolute()
                    .right(px(16.0))
                    .bottom(px(16.0))
                    .px(px(8.0))
                    .py(px(4.0))
                    .rounded(px(tokens.radii.sm))
                    .bg(rgba((theme.bg_panel << 8) | GRAPHICS_ALPHA_90))
                    .border_1()
                    .border_color(rgba((theme.border << 8) | GRAPHICS_ALPHA_50))
                    .text_size(px(11.0))
                    .text_color(rgb(theme.text_muted))
                    .child(appearance.diagnostics),
            )
            .into_any_element()
    }
}

#[derive(Clone, Copy)]
enum GraphicsToolbarAction {
    Reconnect,
    Fullscreen,
    Stop,
}

fn graphics_session_title(session: &WslGraphicsSession) -> String {
    match &session.mode {
        GraphicsSessionMode::Desktop => session.desktop_name.clone(),
        GraphicsSessionMode::App { title, argv } => title
            .clone()
            .or_else(|| argv.first().cloned())
            .unwrap_or_else(|| session.desktop_name.clone()),
    }
}

struct GraphicsChrome<'a> {
    tokens: ThemeTokens,
    i18n: I18n,
    has_background: bool,
    graphics: &'a Entity<GraphicsWorkspaceEntity>,
    host: &'a dyn GraphicsHost,
}
impl GraphicsChrome<'_> {
    fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
        svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }
    fn render_loading_icon(&self, id: &'static str, size: f32, color: Rgba) -> AnyElement {
        oxideterm_gpui_ui::motion::animated_spinner(
            &self.tokens,
            id,
            svg()
                .path(LucideIcon::LoaderCircle.path())
                .size(px(size))
                .text_color(color),
        )
    }
    fn render_graphics_distro_selector(&self, cx: &mut Context<GraphicsSurfaceView>) -> AnyElement {
        let theme = self.tokens.ui;
        let (loading, error, distros_empty, launch_mode, has_sessions) = {
            let graphics = self.graphics.read(cx);
            (
                graphics.loading,
                graphics.error.clone(),
                graphics.distros.is_empty(),
                graphics.launch_mode,
                !graphics.sessions.is_empty(),
            )
        };
        if loading {
            return self.render_graphics_center_state(
                LucideIcon::LoaderCircle,
                self.i18n.t("graphics.loading_distros"),
                theme.accent,
                None,
                cx,
            );
        }

        if let Some(error) = error.as_ref()
            && error == WSL_GRAPHICS_UNAVAILABLE
        {
            return self.render_graphics_not_available(cx);
        }

        if distros_empty && error.is_none() {
            return self.render_graphics_center_state(
                LucideIcon::Monitor,
                self.i18n.t("graphics.no_distros"),
                theme.text_muted,
                None,
                cx,
            );
        }

        let has_background = self.has_background;
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .px(px(GRAPHICS_SELECTOR_PADDING_X))
            .bg(if has_background {
                rgba(0x00000000)
            } else {
                rgb(theme.bg)
            })
            .child(
                div()
                    .w_full()
                    .max_w(px(GRAPHICS_SELECTOR_MAX_W))
                    .flex()
                    .flex_col()
                    .gap(px(GRAPHICS_SELECTOR_GAP))
                    .child(self.render_graphics_mode_tabs(cx))
                    .child(
                        div()
                            .text_size(px(18.0))
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(rgb(theme.text))
                            .child(self.i18n.t(match launch_mode {
                                GraphicsLaunchMode::Desktop => "graphics.select_distro",
                                GraphicsLaunchMode::App => "graphics.app_select_distro",
                            })),
                    )
                    .when_some(error.as_ref(), |panel, error| {
                        panel.child(self.render_graphics_error_box(error))
                    })
                    .child(self.render_graphics_launch_mode(cx))
                    .when(has_sessions, |panel| {
                        panel.child(self.render_graphics_session_list(cx))
                    }),
            )
            .into_any_element()
    }

    fn render_graphics_mode_tabs(&self, cx: &mut Context<GraphicsSurfaceView>) -> AnyElement {
        let theme = self.tokens.ui;
        let graphics = self.graphics.read(cx);
        let desktop_active = graphics.launch_mode == GraphicsLaunchMode::Desktop;
        let app_active = graphics.launch_mode == GraphicsLaunchMode::App;
        div()
            .grid()
            .grid_cols(2)
            .gap(px(2.0))
            .p(px(2.0))
            .rounded(px(self.tokens.radii.md))
            .bg(rgb(theme.bg_panel))
            .child(self.render_graphics_mode_tab(
                "graphics.desktop_mode",
                desktop_active,
                GraphicsLaunchMode::Desktop,
                cx,
            ))
            .child(self.render_graphics_mode_tab(
                "graphics.app_mode",
                app_active,
                GraphicsLaunchMode::App,
                cx,
            ))
            .into_any_element()
    }

    fn render_graphics_mode_tab(
        &self,
        label_key: &'static str,
        active: bool,
        mode: GraphicsLaunchMode,
        cx: &mut Context<GraphicsSurfaceView>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        div()
            .h(px(32.0))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(self.tokens.radii.sm))
            .text_size(px(13.0))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(if active { theme.text } else { theme.text_muted }))
            .bg(if active {
                rgb(theme.bg)
            } else {
                rgba(0x00000000)
            })
            .cursor_pointer()
            .child(self.i18n.t(label_key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    this.graphics.update(cx, |graphics, cx| {
                        graphics.launch_mode = mode;
                        graphics.focused_input =
                            (mode == GraphicsLaunchMode::App).then_some(GraphicsInput::AppCommand);
                        cx.notify();
                    });
                }),
            )
            .into_any_element()
    }

    fn render_graphics_launch_mode(&self, cx: &mut Context<GraphicsSurfaceView>) -> AnyElement {
        match self.graphics.read(cx).launch_mode {
            GraphicsLaunchMode::Desktop => self.render_graphics_desktop_mode(cx),
            GraphicsLaunchMode::App => self.render_graphics_app_mode(cx),
        }
    }

    fn render_graphics_desktop_mode(&self, cx: &mut Context<GraphicsSurfaceView>) -> AnyElement {
        let distros = self.graphics.read(cx).distros.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(self.render_graphics_warning(self.i18n.t("graphics.desktop_experimental"), None))
            .children(
                distros
                    .into_iter()
                    .map(|distro| self.render_graphics_distro_row(distro, cx)),
            )
            .into_any_element()
    }

    fn render_graphics_app_mode(&self, cx: &mut Context<GraphicsSurfaceView>) -> AnyElement {
        let theme = self.tokens.ui;
        let (selected_status, can_start) = {
            let graphics = self.graphics.read(cx);
            (
                graphics
                    .selected_distro
                    .as_ref()
                    .and_then(|name| graphics.wslg_statuses.get(name))
                    .cloned(),
                graphics.selected_distro.is_some()
                    && !graphics.app_command.trim().is_empty()
                    && graphics.status != GraphicsStatus::Starting,
            )
        };
        div()
            .flex()
            .flex_col()
            .gap(px(12.0))
            .child(self.render_graphics_warning(
                self.i18n.t("graphics.desktop_experimental"),
                Some(self.i18n.t("graphics.app_experimental_note")),
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(self.render_graphics_label("graphics.app_distro_label"))
                    .child(self.render_graphics_app_distro_selector(cx))
                    .when_some(selected_status.as_ref(), |field, status| {
                        field.child(self.render_graphics_wslg_badge(Some(status)))
                    }),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(self.render_graphics_label("graphics.app_command_label"))
                    .child(self.host.command_input(cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("graphics.app_common_apps")),
                    )
                    .child(
                        div()
                            .grid()
                            .grid_cols(2)
                            .gap(px(GRAPHICS_COMMON_APP_COL_GAP))
                            .children(COMMON_APPS.iter().map(|(label, command)| {
                                self.render_graphics_common_app_button(label, command, cx)
                            })),
                    ),
            )
            .child(
                button_with(
                    &self.tokens,
                    self.i18n.t("graphics.start_app"),
                    ButtonOptions {
                        variant: ButtonVariant::Default,
                        size: ButtonSize::Default,
                        radius: ButtonRadius::Md,
                        disabled: !can_start,
                    },
                )
                .w_full()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        if this.graphics.read(cx).selected_distro.is_some()
                            && !this.graphics.read(cx).app_command.trim().is_empty()
                        {
                            this.graphics
                                .update(cx, |graphics, cx| graphics.start_graphics_app(cx));
                        }
                    }),
                ),
            )
            .into_any_element()
    }

    fn render_graphics_session_list(&self, cx: &mut Context<GraphicsSurfaceView>) -> AnyElement {
        let sessions = self.graphics.read(cx).sessions.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(
                div()
                    .text_size(px(12.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(self.tokens.ui.text_muted))
                    .child(self.i18n.t("graphics.tab_title")),
            )
            .children(
                sessions
                    .into_iter()
                    .map(|session| self.render_graphics_session_row(session, cx)),
            )
            .into_any_element()
    }

    fn render_graphics_session_row(
        &self,
        session: WslGraphicsSession,
        cx: &mut Context<GraphicsSurfaceView>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let reconnect_session_id = session.id.clone();
        let stop_session_id = session.id.clone();
        div()
            .flex()
            .items_center()
            .gap(px(10.0))
            .px(px(10.0))
            .py(px(8.0))
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgb(theme.border))
            .bg(rgb(theme.bg))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(graphics_session_title(&session)),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.0))
                            .text_color(rgb(theme.text_muted))
                            .child(session.distro.clone()),
                    ),
            )
            .child(
                button_with(
                    &self.tokens,
                    self.i18n.t("graphics.reconnect"),
                    ButtonOptions {
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        radius: ButtonRadius::Md,
                        disabled: false,
                    },
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        this.graphics.update(cx, |graphics, cx| {
                            graphics
                                .reconnect_graphics_session_id(reconnect_session_id.clone(), cx);
                        });
                    }),
                ),
            )
            .child(
                button_with(
                    &self.tokens,
                    self.i18n.t("graphics.stop"),
                    ButtonOptions {
                        variant: ButtonVariant::Outline,
                        size: ButtonSize::Sm,
                        radius: ButtonRadius::Md,
                        disabled: false,
                    },
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        this.graphics.update(cx, |graphics, cx| {
                            graphics.stop_graphics_session_id(stop_session_id.clone(), cx);
                        });
                    }),
                ),
            )
            .into_any_element()
    }

    fn render_graphics_label(&self, key: &'static str) -> AnyElement {
        div()
            .text_size(px(13.0))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(self.tokens.ui.text))
            .child(self.i18n.t(key))
            .into_any_element()
    }

    fn render_graphics_distro_row(
        &self,
        distro: WslDistro,
        cx: &mut Context<GraphicsSurfaceView>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let graphics = self.graphics.read(cx);
        let status = graphics.wslg_statuses.get(&distro.name);
        let distro_name = distro.name.clone();
        div()
            .flex()
            .items_center()
            .gap(px(GRAPHICS_DISTRO_ROW_GAP))
            .px(px(GRAPHICS_DISTRO_ROW_PADDING_X))
            .py(px(GRAPHICS_DISTRO_ROW_PADDING_Y))
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgb(theme.border))
            .bg(rgba(0x00000000))
            .cursor_pointer()
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .text_size(px(14.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(div().truncate().child(distro.name.clone()))
                            .when(distro.is_default, |name_row| {
                                name_row.child(self.render_graphics_default_badge())
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .text_size(px(12.0))
                            .text_color(rgb(theme.text_muted))
                            .child(if distro.is_running {
                                self.i18n.t("graphics.distro_running")
                            } else {
                                self.i18n.t("graphics.distro_stopped")
                            })
                            .child(self.render_graphics_wslg_badge(status)),
                    ),
            )
            .child(Self::render_lucide_icon(
                LucideIcon::ChevronRight,
                16.0,
                rgb(theme.text_muted),
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    this.graphics.update(cx, |graphics, cx| {
                        graphics.start_graphics_desktop(distro_name.clone(), cx);
                    });
                }),
            )
            .into_any_element()
    }

    fn render_graphics_app_distro_selector(
        &self,
        cx: &mut Context<GraphicsSurfaceView>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        div()
            .flex()
            .flex_col()
            .gap(px(6.0))
            .children(self.graphics.read(cx).distros.iter().map(|distro| {
                let selected =
                    self.graphics.read(cx).selected_distro.as_deref() == Some(&distro.name);
                let distro_name = distro.name.clone();
                div()
                    .h(px(34.0))
                    .px(px(10.0))
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .rounded(px(self.tokens.radii.sm))
                    .border_1()
                    .border_color(rgb(if selected { theme.accent } else { theme.border }))
                    .bg(if selected {
                        rgba((theme.accent << 8) | GRAPHICS_ALPHA_10)
                    } else {
                        rgb(theme.bg)
                    })
                    .text_size(px(13.0))
                    .text_color(rgb(theme.text))
                    .cursor_pointer()
                    .child(div().flex_1().truncate().child(format!(
                        "{}{}{}",
                        distro.name,
                        if distro.is_default { " (Default)" } else { "" },
                        if distro.is_running {
                            String::new()
                        } else {
                            format!(" - {}", self.i18n.t("graphics.distro_stopped"))
                        }
                    )))
                    .child(Self::render_lucide_icon(
                        LucideIcon::Check,
                        14.0,
                        rgb(if selected { theme.accent } else { theme.bg }),
                    ))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.graphics.update(cx, |graphics, cx| {
                                graphics.selected_distro = Some(distro_name.clone());
                                cx.notify();
                            });
                        }),
                    )
            }))
            .into_any_element()
    }

    fn render_graphics_common_app_button(
        &self,
        label: &str,
        command: &str,
        cx: &mut Context<GraphicsSurfaceView>,
    ) -> AnyElement {
        let command = command.to_string();
        button_with(
            &self.tokens,
            label.to_string(),
            ButtonOptions {
                variant: ButtonVariant::Outline,
                size: ButtonSize::Sm,
                radius: ButtonRadius::Md,
                disabled: false,
            },
        )
        .justify_start()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _event, _window, cx| {
                this.graphics.update(cx, |graphics, cx| {
                    graphics.app_command = command.clone();
                    graphics.focused_input = Some(GraphicsInput::AppCommand);
                    cx.notify();
                });
            }),
        )
        .into_any_element()
    }

    fn render_graphics_toolbar(
        &self,
        window: &mut Window,
        cx: &mut Context<GraphicsSurfaceView>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let session = self.graphics.read(cx).session.clone();
        let session_missing = session.is_none();
        div()
            .absolute()
            .top(px(GRAPHICS_TOOLBAR_TOP))
            .left(px(GRAPHICS_TOOLBAR_TOP))
            .right(px(GRAPHICS_TOOLBAR_TOP))
            .flex()
            .items_center()
            .gap(px(GRAPHICS_TOOLBAR_GAP))
            .px(px(GRAPHICS_TOOLBAR_PADDING_X))
            .py(px(GRAPHICS_TOOLBAR_PADDING_Y))
            .rounded(px(self.tokens.radii.md))
            .bg(rgba((theme.bg_panel << 8) | GRAPHICS_ALPHA_90))
            .border_1()
            .border_color(rgba((theme.border << 8) | GRAPHICS_ALPHA_50))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .min_w(px(0.0))
                    .flex_1()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .truncate()
                            .child(
                                session
                                    .as_ref()
                                    .map(graphics_session_title)
                                    .unwrap_or_default(),
                            ),
                    )
                    .when_some(session.as_ref(), |meta, session| {
                        meta.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .text_size(px(11.0))
                                .text_color(rgb(theme.text_muted))
                                .child(session.distro.clone())
                                .when(
                                    matches!(session.mode, GraphicsSessionMode::App { .. }),
                                    |row| row.child(self.i18n.t("graphics.app_mode")),
                                )
                                .child(self.i18n.t("graphics.desktop_experimental")),
                        )
                    }),
            )
            .child(self.render_graphics_toolbar_button(
                "graphics.reconnect",
                ButtonVariant::Secondary,
                session_missing,
                GraphicsToolbarAction::Reconnect,
                window,
                cx,
            ))
            .child(self.render_graphics_toolbar_button(
                "graphics.fullscreen",
                ButtonVariant::Secondary,
                false,
                GraphicsToolbarAction::Fullscreen,
                window,
                cx,
            ))
            .child(self.render_graphics_toolbar_button(
                "graphics.stop",
                ButtonVariant::Destructive,
                session_missing,
                GraphicsToolbarAction::Stop,
                window,
                cx,
            ))
            .into_any_element()
    }

    fn render_graphics_toolbar_button(
        &self,
        label_key: &'static str,
        variant: ButtonVariant,
        disabled: bool,
        action: GraphicsToolbarAction,
        _window: &mut Window,
        cx: &mut Context<GraphicsSurfaceView>,
    ) -> AnyElement {
        // Graphics toolbar buttons are shadcn-style Tauri actions; route
        // disabled activation through the same workspace guard as other toolbars.
        oxideterm_gpui_ui::button::toolbar_action_button(
            &self.tokens,
            self.i18n.t(label_key),
            None,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled,
                },
                ..ToolbarButtonOptions::default()
            },
            cx.listener(move |this, _event, window, cx| {
                match action {
                    GraphicsToolbarAction::Reconnect => {
                        if this.graphics.read(cx).session.is_some() {
                            this.graphics.update(cx, |graphics, cx| {
                                graphics.reconnect_graphics_session(cx);
                            });
                        }
                    }
                    GraphicsToolbarAction::Fullscreen => window.toggle_fullscreen(),
                    GraphicsToolbarAction::Stop => {
                        this.graphics
                            .update(cx, |graphics, cx| graphics.stop_graphics_session(cx));
                    }
                }
                cx.notify();
            }),
        )
        .into_any_element()
    }

    fn render_graphics_status_overlay(&self, cx: &mut Context<GraphicsSurfaceView>) -> AnyElement {
        let theme = self.tokens.ui;
        let graphics = self.graphics.read(cx);
        let (icon, text, color) = match graphics.status {
            GraphicsStatus::Starting => (
                LucideIcon::LoaderCircle,
                self.i18n.t("graphics.starting"),
                theme.accent,
            ),
            GraphicsStatus::Disconnected => (
                LucideIcon::WifiOff,
                self.i18n.t("graphics.disconnected"),
                GRAPHICS_AMBER_500,
            ),
            GraphicsStatus::Error => (
                LucideIcon::AlertCircle,
                graphics
                    .error
                    .clone()
                    .unwrap_or_else(|| self.i18n.t("graphics.error")),
                GRAPHICS_RED_400,
            ),
            _ => (
                LucideIcon::LoaderCircle,
                self.i18n.t("graphics.starting"),
                theme.accent,
            ),
        };
        div()
            .absolute()
            .left(px(0.0))
            .right(px(0.0))
            .bottom(px(GRAPHICS_STATUS_OVERLAY_BOTTOM))
            .flex()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(520.0))
                    .min_w(px(0.0))
                    .px(px(GRAPHICS_STATUS_OVERLAY_PADDING_X))
                    .py(px(GRAPHICS_STATUS_OVERLAY_PADDING_Y))
                    .rounded(px(self.tokens.radii.md))
                    .bg(rgba((theme.bg_panel << 8) | GRAPHICS_ALPHA_90))
                    .border_1()
                    .border_color(rgba((theme.border << 8) | GRAPHICS_ALPHA_50))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(if matches!(icon, LucideIcon::LoaderCircle) {
                        self.render_loading_icon("graphics-status-loading", 16.0, rgb(color))
                    } else {
                        Self::render_lucide_icon(icon, 16.0, rgb(color))
                    })
                    .child(
                        div()
                            // Long prerequisite errors must shrink and wrap inside the overlay.
                            .min_w(px(0.0))
                            .flex_1()
                            .whitespace_normal()
                            .text_size(px(13.0))
                            .text_color(rgb(theme.text))
                            .child(text),
                    )
                    .when(
                        matches!(
                            graphics.status,
                            GraphicsStatus::Disconnected | GraphicsStatus::Error
                        ) && graphics.session.is_some(),
                        |overlay| {
                            overlay.child(
                                button_with(
                                    &self.tokens,
                                    self.i18n.t("graphics.reconnect"),
                                    ButtonOptions {
                                        variant: ButtonVariant::Outline,
                                        size: ButtonSize::Sm,
                                        radius: ButtonRadius::Md,
                                        disabled: false,
                                    },
                                )
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _event, _window, cx| {
                                        this.graphics.update(cx, |graphics, cx| {
                                            graphics.reconnect_graphics_session(cx);
                                        });
                                    }),
                                ),
                            )
                        },
                    ),
            )
            .into_any_element()
    }

    fn render_graphics_center_state(
        &self,
        icon: LucideIcon,
        label: String,
        color: u32,
        action: Option<String>,
        cx: &mut Context<GraphicsSurfaceView>,
    ) -> AnyElement {
        let has_background = self.has_background;
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(if has_background {
                rgba(0x00000000)
            } else {
                rgb(self.tokens.ui.bg)
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.0))
                    .text_align(gpui::TextAlign::Center)
                    .child(if matches!(icon, LucideIcon::LoaderCircle) {
                        self.render_loading_icon("graphics-center-loading", 28.0, rgb(color))
                    } else {
                        Self::render_lucide_icon(icon, 28.0, rgb(color))
                    })
                    .child(
                        div()
                            .max_w(px(GRAPHICS_SELECTOR_MAX_W))
                            .text_size(px(14.0))
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(label),
                    )
                    .when_some(action, |panel, label| {
                        panel.child(
                            button_with(
                                &self.tokens,
                                label,
                                ButtonOptions {
                                    variant: ButtonVariant::Outline,
                                    size: ButtonSize::Sm,
                                    radius: ButtonRadius::Md,
                                    disabled: false,
                                },
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _event, _window, cx| {
                                    this.graphics.update(cx, |graphics, cx| {
                                        graphics.start_graphics_load_if_needed(true);
                                        cx.notify();
                                    });
                                }),
                            ),
                        )
                    }),
            )
            .into_any_element()
    }

    fn render_graphics_not_available(&self, _cx: &mut Context<GraphicsSurfaceView>) -> AnyElement {
        let theme = self.tokens.ui;
        let has_background = self.has_background;
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .px(px(GRAPHICS_SELECTOR_PADDING_X))
            .bg(if has_background {
                rgba(0x00000000)
            } else {
                rgb(theme.bg)
            })
            .child(
                div()
                    .w_full()
                    .max_w(px(GRAPHICS_SELECTOR_MAX_W))
                    .rounded(px(self.tokens.radii.md))
                    .border_1()
                    .border_color(rgba((GRAPHICS_AMBER_500 << 8) | GRAPHICS_ALPHA_20))
                    .bg(rgba((GRAPHICS_AMBER_500 << 8) | GRAPHICS_ALPHA_10))
                    .p(px(16.0))
                    .flex()
                    .gap(px(12.0))
                    .child(Self::render_lucide_icon(
                        LucideIcon::AlertTriangle,
                        20.0,
                        rgb(GRAPHICS_AMBER_500),
                    ))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .text_size(px(14.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(theme.text))
                                    .child(self.i18n.t("graphics.not_available")),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb(theme.text_muted))
                                    .child(self.i18n.t("graphics.no_distros")),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_graphics_error_box(&self, error: &str) -> AnyElement {
        div()
            .px(px(GRAPHICS_WARNING_PADDING_X))
            .py(px(GRAPHICS_WARNING_PADDING_Y))
            .rounded(px(self.tokens.radii.md))
            .bg(rgba((GRAPHICS_RED_500 << 8) | GRAPHICS_ALPHA_10))
            .text_color(rgb(GRAPHICS_RED_400))
            .text_size(px(13.0))
            .child(error.to_string())
            .into_any_element()
    }

    fn render_graphics_warning(&self, strong: String, detail: Option<String>) -> AnyElement {
        div()
            .px(px(GRAPHICS_WARNING_PADDING_X))
            .py(px(GRAPHICS_WARNING_PADDING_Y))
            .rounded(px(self.tokens.radii.md))
            .bg(rgba((GRAPHICS_AMBER_500 << 8) | GRAPHICS_ALPHA_10))
            .border_1()
            .border_color(rgba((GRAPHICS_AMBER_500 << 8) | GRAPHICS_ALPHA_20))
            .text_size(px(12.0))
            .text_color(rgb(GRAPHICS_AMBER_500))
            .child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(4.0))
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(strong))
                    .when_some(detail, |line, detail| {
                        // WSL diagnostics can be longer than the settings
                        // column, so allow the detail to wrap within the card.
                        line.child(div().min_w(px(0.0)).child(detail))
                    }),
            )
            .into_any_element()
    }

    fn render_graphics_default_badge(&self) -> AnyElement {
        let theme = self.tokens.ui;
        div()
            .ml(px(8.0))
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(self.tokens.radii.sm))
            .bg(rgba((theme.accent << 8) | GRAPHICS_ALPHA_10))
            .text_size(px(11.0))
            .text_color(rgb(theme.accent))
            .child("Default")
            .into_any_element()
    }

    fn render_graphics_wslg_badge(&self, status: Option<&WslgStatus>) -> AnyElement {
        let Some(status) = status else {
            return div()
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(self.tokens.radii.sm))
                .bg(rgba((self.tokens.ui.text_muted << 8) | GRAPHICS_ALPHA_10))
                .text_size(px(GRAPHICS_BADGE_TEXT_SIZE))
                .text_color(rgb(self.tokens.ui.text_muted))
                .child("WSLg N/A")
                .into_any_element();
        };
        if !status.available {
            return div()
                .px(px(6.0))
                .py(px(2.0))
                .rounded(px(self.tokens.radii.sm))
                .bg(rgba((self.tokens.ui.text_muted << 8) | GRAPHICS_ALPHA_10))
                .text_size(px(GRAPHICS_BADGE_TEXT_SIZE))
                .text_color(rgb(self.tokens.ui.text_muted))
                .child("WSLg N/A")
                .into_any_element();
        }
        let label = match (status.wayland, status.x11) {
            (true, true) => "Wayland + X11",
            (true, false) => "Wayland",
            (false, true) => "X11",
            (false, false) => "WSLg",
        };
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(6.0))
                    .py(px(2.0))
                    .rounded(px(self.tokens.radii.sm))
                    .bg(rgba((GRAPHICS_GREEN_500 << 8) | GRAPHICS_ALPHA_10))
                    .text_size(px(GRAPHICS_BADGE_TEXT_SIZE))
                    .text_color(rgb(GRAPHICS_GREEN_500))
                    .child(
                        div()
                            .size(px(GRAPHICS_DOT_SIZE))
                            .rounded_full()
                            .bg(rgb(GRAPHICS_GREEN_500)),
                    )
                    .child(label.to_string()),
            )
            .when(!status.has_openbox, |row| {
                row.child(
                    div()
                        .px(px(6.0))
                        .py(px(2.0))
                        .rounded(px(self.tokens.radii.sm))
                        .bg(rgba((GRAPHICS_AMBER_500 << 8) | GRAPHICS_ALPHA_10))
                        .text_size(px(GRAPHICS_BADGE_TEXT_SIZE))
                        .text_color(rgb(GRAPHICS_AMBER_500))
                        .child(self.i18n.t("graphics.openbox_missing")),
                )
            })
            .into_any_element()
    }
}
