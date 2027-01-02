// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

mod capture;
mod chips;
use crate::TerminalTools;
pub use capture::{CaptureAction, capture_menu};
use gpui::{prelude::*, *};
use oxideterm_environment::{
    CurrentDirectoryScope, CurrentDirectorySnapshot, CurrentDirectorySource, GitRepositorySnapshot,
    ProjectSnapshot,
};
use oxideterm_gpui_command_sender::{
    TerminalCommandSenderEntity, directory,
    toolbar::{
        self, BarButton, Buttons, TERMINAL_COMMAND_CONTEXT_CHIP_MAX_WIDTH,
        TERMINAL_COMMAND_PROJECT_CHIP_MAX_WIDTH, Toolbar, ToolbarAction,
    },
};
use oxideterm_gpui_ui::{
    ContextChipOptions,
    button::ButtonRadius,
    context_chip,
    icons::LucideIcon,
    select::{OverlayAnchor, SelectAnchorId, select_anchor_probe},
};
use oxideterm_i18n::I18n;
use oxideterm_terminal_recording::format_recording_elapsed;
use oxideterm_theme::ThemeTokens;

pub enum BarEvent {
    Directory,
    Git,
    Project,
    Broadcast,
    Options,
    Capture,
    LongLine,
}
pub trait BarHost {
    fn event(&self, event: BarEvent, cx: &mut App);
    fn action(&self, action: ToolbarAction, window: &mut Window, cx: &mut App);
    fn anchor(&self, anchor: OverlayAnchor, cx: &mut App);
    fn hint(&self, id: &'static str, data: Option<(String, f32, f32)>, cx: &mut App);
}

pub struct BarContent {
    pub buttons: Buttons,
    pub overlays: [Option<AnyElement>; 5],
    pub context: Option<String>,
    pub directory: Option<(Option<CurrentDirectorySnapshot>, Option<String>, bool)>,
    pub git: Option<std::sync::Arc<GitRepositorySnapshot>>,
    pub project: Option<std::sync::Arc<ProjectSnapshot>>,
    pub quick_monitor: Option<AnyElement>,
    pub split: Option<bool>,
    pub quick: Option<bool>,
    pub search: bool,
    pub broadcast_enabled: bool,
    pub broadcast_label: String,
    pub options_popover_open: bool,
    pub options_has_active_indicator: bool,
    pub long_line_view_active: bool,
    pub recording: Option<std::time::Duration>,
    pub recording_menu: Option<AnyElement>,
    pub session_log_active: bool,
}
#[derive(IntoElement)]
pub struct TerminalBar {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub mono_font: SharedString,
    pub terminal: Entity<TerminalTools>,
    pub terminal_command_sender: Entity<TerminalCommandSenderEntity>,
    pub background: Rgba,
    pub border: Rgba,
    pub divider: Rgba,
    pub host: Box<dyn BarHost>,
    pub content: BarContent,
}

// Only callbacks outlive this frame; snapshots and transient elements are consumed in place.
struct BarEvents {
    host: Box<dyn BarHost>,
    terminal: Entity<TerminalTools>,
}
impl BarEvents {
    fn toolbar_action(
        &mut self,
        action: ToolbarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.host.action(action, window, cx)
    }
    fn update_select_anchor(&self, anchor: OverlayAnchor, cx: &mut App) {
        self.host.anchor(anchor, cx)
    }
    fn queue_workspace_tooltip(
        &self,
        id: &'static str,
        title: String,
        x: f32,
        y: f32,
        cx: &mut App,
    ) {
        self.host.hint(id, Some((title, x, y)), cx)
    }
    fn clear_workspace_tooltip(&self, id: &'static str, cx: &mut App) {
        self.host.hint(id, None, cx)
    }
    pub(super) fn toolbar_hint(
        &mut self,
        id: &'static str,
        data: Option<(String, gpui::Point<gpui::Pixels>)>,
        cx: &mut Context<Self>,
    ) {
        if let Some((title, position)) = data {
            self.queue_workspace_tooltip(id, title, position.x.into(), position.y.into(), cx);
        } else {
            self.clear_workspace_tooltip(id, cx);
        }
    }
}
impl RenderOnce for TerminalBar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.terminal.entity_id().as_u64();
        let events = window.use_keyed_state(("terminal-bar", id), cx, |_, _| BarEvents {
            host: self.host,
            terminal: self.terminal.clone(),
        });
        let view = BarView {
            tokens: self.tokens,
            i18n: self.i18n,
            mono_font: self.mono_font,
            terminal: self.terminal,
            terminal_command_sender: self.terminal_command_sender,
            background: self.background,
            border: self.border,
            divider: self.divider,
        };
        events.update(cx, |_, cx| view.draw(self.content, cx))
    }
}
struct BarView {
    tokens: ThemeTokens,
    i18n: I18n,
    mono_font: SharedString,
    terminal: Entity<TerminalTools>,
    terminal_command_sender: Entity<TerminalCommandSenderEntity>,
    background: Rgba,
    border: Rgba,
    divider: Rgba,
}
impl BarView {
    fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
        svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }
    fn draw(&self, content: BarContent, cx: &mut Context<BarEvents>) -> AnyElement {
        let theme = self.tokens.ui;
        let workspace = cx.entity();
        let BarContent {
            buttons,
            overlays,
            context,
            directory,
            git,
            project,
            quick_monitor,
            split,
            quick,
            search,
            broadcast_enabled,
            broadcast_label,
            options_popover_open,
            options_has_active_indicator,
            long_line_view_active,
            recording,
            mut recording_menu,
            session_log_active,
        } = content;
        let long_line_disable_tooltip = self.i18n.t("terminal.long_line_view.disable");
        let capture_menu_tooltip_title = if session_log_active {
            self.i18n.t("terminal.session_log.title")
        } else {
            self.i18n.t("terminal.recording.title")
        };
        let mut bar = if self.tokens.is_modern_shell() {
            // The enclosing Modern floating dock card owns the unified glass
            // fill and outer border; keep the toolbar row itself transparent so
            // alpha never stacks over `modern_floating_dock_background`.
            toolbar::toolbar_base(rgba(0x00000000), rgba(0x00000000))
        } else {
            toolbar::toolbar_base(self.background, self.border)
        };
        for overlay in overlays.into_iter().flatten() {
            bar = bar.child(overlay);
        }
        let context = context.map(|label| self.render_terminal_context_chip(label, cx));
        let directory = directory
            .filter(|_| buttons.shows(BarButton::Directory))
            .map(|(snapshot, host, pending)| {
                self.render_terminal_cwd_chip(snapshot, host, pending, cx)
            });
        let git = git
            .filter(|_| buttons.shows(BarButton::Git))
            .map(|snapshot| self.render_terminal_git_chip(&snapshot, cx));
        let project = project
            .filter(|_| buttons.shows(BarButton::Project))
            .map(|snapshot| self.render_terminal_project_chip(&snapshot, cx));
        let recording_active = recording.is_some();
        let recording_open = recording_menu.is_some();
        let broadcast = (broadcast_enabled || buttons.shows(BarButton::Broadcast)).then(|| {
            select_anchor_probe(
                SelectAnchorId::TerminalBroadcastMenu,
                if broadcast_enabled && !broadcast_label.is_empty() {
                    // Merge active broadcast target count into the broadcast
                    // trigger instead of showing a duplicate status pill.
                    let tooltip_title = self.i18n.t("terminal.broadcast.select_targets");
                    div()
                        .id("terminal-command-broadcast")
                        .relative()
                        .h(px(22.0))
                        .px(px(6.0))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .rounded(px(if self.tokens.is_modern_shell() {
                            self.tokens.radii.modern_capsule(22.0)
                        } else {
                            self.tokens.radii.md
                        }))
                        .border_1()
                        .border_color(rgba((theme.accent << 8) | 0x4d))
                        .bg(rgba((theme.accent << 8) | 0x20))
                        .cursor_pointer()
                        .hover(|chip| chip.bg(rgba((theme.accent << 8) | 0x33)))
                        .text_size(px(11.0))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(theme.accent))
                        .child(Self::render_lucide_icon(
                            LucideIcon::Radio,
                            13.0,
                            rgb(theme.accent),
                        ))
                        .child(broadcast_label)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _event, _window, cx| {
                                this.host.event(BarEvent::Broadcast, cx);
                                cx.stop_propagation();
                            }),
                        )
                        .on_mouse_move(cx.listener(
                            move |this, event: &MouseMoveEvent, _window, cx| {
                                this.queue_workspace_tooltip(
                                    "terminal-command-broadcast",
                                    tooltip_title.clone(),
                                    f32::from(event.position.x) + 12.0,
                                    f32::from(event.position.y) + 16.0,
                                    cx,
                                );
                            },
                        ))
                        .on_hover(cx.listener(|this, hovered: &bool, _window, cx| {
                            if !*hovered {
                                this.clear_workspace_tooltip("terminal-command-broadcast", cx);
                            }
                        }))
                        .into_any_element()
                } else {
                    self.terminal_command_action_button(
                        LucideIcon::Radio,
                        if broadcast_enabled {
                            rgb(theme.accent)
                        } else {
                            rgb(theme.text_muted)
                        },
                        false,
                        Some(if broadcast_enabled {
                            rgba((theme.accent << 8) | 0x26)
                        } else {
                            rgba(0x00000000)
                        }),
                        "terminal-command-broadcast",
                        self.i18n.t("terminal.broadcast.select_targets"),
                        |this, _event, _window, cx| {
                            this.host.event(BarEvent::Broadcast, cx);
                            cx.stop_propagation();
                        },
                        cx,
                    )
                    .relative()
                    .into_any_element()
                },
                {
                    let workspace = workspace.clone();
                    move |anchor, _window, cx| {
                        let _ = workspace.update(cx, |this, cx| {
                            this.update_select_anchor(anchor, cx);
                        });
                    }
                },
            )
            .into_any_element()
        });
        let toolbar = Toolbar {
            buttons,
            tokens: &self.tokens,
            i18n: &self.i18n,
            divider: self.divider,
            context,
            directory,
            git,
            project,
            quick_monitor,
            split,
            quick,
            broadcast,
            search: Some(search),
        };
        let options_visible = buttons.shows(BarButton::Options) || options_popover_open;
        let capture_visible = buttons.shows(BarButton::Capture)
            || recording_open
            || recording_active
            || session_log_active;
        let bar = toolbar.render(
            bar,
            &self.terminal_command_sender,
            cx,
            BarEvents::toolbar_action,
            BarEvents::toolbar_hint,
            (options_visible || capture_visible || long_line_view_active).then_some(
                |actions: gpui::Div, cx: &mut Context<BarEvents>| {
                    actions
                        .when(long_line_view_active, |actions| {
                            // Long-line view changes terminal wrapping/scrolling behavior,
                            // so surface a one-click exit chip while it is active.
                            let tooltip_title = long_line_disable_tooltip.clone();
                            actions.child(
                                div()
                                    .id("terminal-command-long-line-view")
                                    .h(px(22.0))
                                    .px(px(6.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .rounded(px(if self.tokens.is_modern_shell() {
                                        self.tokens.radii.modern_capsule(22.0)
                                    } else {
                                        self.tokens.radii.md
                                    }))
                                    .border_1()
                                    .border_color(rgba((theme.accent << 8) | 0x4d))
                                    .bg(rgba((theme.accent << 8) | 0x20))
                                    .cursor_pointer()
                                    .hover(|chip| chip.bg(rgba((theme.accent << 8) | 0x33)))
                                    .text_size(px(11.0))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(theme.accent))
                                    .child(Self::render_lucide_icon(
                                        LucideIcon::ArrowLeftRight,
                                        12.0,
                                        rgb(theme.accent),
                                    ))
                                    .child(self.i18n.t("terminal.view_menu.long_line"))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _event, _window, cx| {
                                            this.host.event(BarEvent::LongLine, cx);
                                            cx.stop_propagation();
                                        }),
                                    )
                                    .on_mouse_move(cx.listener(
                                        move |this, event: &MouseMoveEvent, _window, cx| {
                                            this.queue_workspace_tooltip(
                                                "terminal-command-long-line-view",
                                                tooltip_title.clone(),
                                                f32::from(event.position.x) + 12.0,
                                                f32::from(event.position.y) + 16.0,
                                                cx,
                                            );
                                        },
                                    ))
                                    .on_hover(cx.listener(|this, hovered: &bool, _window, cx| {
                                        if !*hovered {
                                            this.clear_workspace_tooltip(
                                                "terminal-command-long-line-view",
                                                cx,
                                            );
                                        }
                                    })),
                            )
                        })
                        .when(options_visible, |actions| {
                            actions.child(select_anchor_probe(
                                SelectAnchorId::TerminalHighlightRuleSet,
                                div()
                                    .relative()
                                    .flex_none()
                                    .child(self.terminal_command_action_button(
                                        LucideIcon::Settings,
                                        if options_popover_open {
                                            rgb(theme.accent)
                                        } else {
                                            rgb(theme.text_muted)
                                        },
                                        false,
                                        Some(if options_popover_open {
                                            rgba((theme.accent << 8) | 0x26)
                                        } else {
                                            rgba(0x00000000)
                                        }),
                                        "terminal-command-view-options",
                                        self.i18n.t("terminal.view_menu.title"),
                                        |this, _event, _window, cx| {
                                            this.host.event(BarEvent::Options, cx);
                                            cx.stop_propagation();
                                        },
                                        cx,
                                    ))
                                    .when(options_has_active_indicator, |anchor| {
                                        anchor.child(
                                            div()
                                                .absolute()
                                                .top(px(3.0))
                                                .right(px(3.0))
                                                .size(px(5.0))
                                                .rounded_full()
                                                .bg(rgb(theme.accent)),
                                        )
                                    }),
                                {
                                    let workspace = workspace.clone();
                                    move |anchor, _window, cx| {
                                        let _ = workspace.update(cx, |this, cx| {
                                            this.update_select_anchor(anchor, cx);
                                        });
                                    }
                                },
                            ))
                        })
                        .when(recording_active, |actions| {
                            // Recording pause/stop/discard actions live in the floating
                            // recording control overlay; keep only elapsed status here.
                            actions.child(
                                div()
                                    .h(px(22.0))
                                    .px(px(6.0))
                                    .flex()
                                    .items_center()
                                    .gap(px(4.0))
                                    .rounded(px(if self.tokens.is_modern_shell() {
                                        self.tokens.radii.modern_capsule(22.0)
                                    } else {
                                        self.tokens.radii.md
                                    }))
                                    .border_1()
                                    .border_color(rgba((theme.error << 8) | 0x4d))
                                    .bg(rgba((theme.error << 8) | 0x1a))
                                    .font_family(self.mono_font.clone())
                                    .text_size(px(11.0))
                                    .text_color(rgb(theme.error))
                                    .child(Self::render_lucide_icon(
                                        LucideIcon::Circle,
                                        8.0,
                                        rgb(theme.error),
                                    ))
                                    .child(format_recording_elapsed(recording.unwrap_or_default())),
                            )
                        })
                        .when(!recording_active && capture_visible, |actions| {
                            actions.child(
                                div()
                                    .relative()
                                    .flex_none()
                                    .child(self.terminal_command_action_button(
                                        if session_log_active {
                                            LucideIcon::FileText
                                        } else {
                                            LucideIcon::FileVideo
                                        },
                                        if session_log_active {
                                            rgb(theme.accent)
                                        } else {
                                            rgb(theme.text_muted)
                                        },
                                        false,
                                        Some(if recording_open {
                                            rgba((theme.accent << 8) | 0x26)
                                        } else {
                                            rgba(0x00000000)
                                        }),
                                        "terminal-command-recording-menu",
                                        capture_menu_tooltip_title.clone(),
                                        |this, _event, _window, cx| {
                                            this.host.event(BarEvent::Capture, cx);
                                            cx.stop_propagation();
                                        },
                                        cx,
                                    ))
                                    .when(recording_open, |anchor| {
                                        // Keep the menu in the toolbar button's local coordinate
                                        // owner so its anchor is current in the same draw pass.
                                        anchor.children(recording_menu.take())
                                    }),
                            )
                        })
                        .when(recording_active, |actions| {
                            actions.child(
                                div()
                                    .relative()
                                    .flex_none()
                                    .child(self.terminal_command_action_button(
                                        LucideIcon::FileText,
                                        if session_log_active {
                                            rgb(theme.accent)
                                        } else {
                                            rgb(theme.text_muted)
                                        },
                                        false,
                                        Some(if recording_open {
                                            rgba((theme.accent << 8) | 0x26)
                                        } else {
                                            rgba(0x00000000)
                                        }),
                                        "terminal-command-session-log-menu",
                                        self.i18n.t("terminal.session_log.title"),
                                        |this, _event, _window, cx| {
                                            this.host.event(BarEvent::Capture, cx);
                                            cx.stop_propagation();
                                        },
                                        cx,
                                    ))
                                    .when(recording_open, |anchor| {
                                        anchor.children(recording_menu.take())
                                    }),
                            )
                        })
                },
            ),
        );
        select_anchor_probe(
            SelectAnchorId::TerminalCommandBar,
            bar,
            move |anchor, _window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.update_select_anchor(anchor, cx);
                });
            },
        )
        .into_any_element()
    }
}
