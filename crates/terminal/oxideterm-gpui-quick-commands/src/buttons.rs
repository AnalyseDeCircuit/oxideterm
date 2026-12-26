use gpui::{
    App, Context, InteractiveElement, MouseDownEvent, MouseMoveEvent, StatefulInteractiveElement,
    Styled, Window, rgb, rgba,
};
use oxideterm_gpui_ui::button::{
    ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, IconButtonOptions, ToolbarButtonOptions,
};

use crate::bridge::QuickCommandsRequest;
use crate::view::QuickCommandsView;
use oxideterm_gpui_ui::icons::LucideIcon;

impl QuickCommandsView {
    pub(super) fn quick_command_hover_bg(&self) -> gpui::Rgba {
        if self.tokens.is_modern_shell() {
            oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
        } else {
            rgb(self.tokens.ui.bg_hover)
        }
    }

    pub(super) fn quick_command_icon_button(
        &self,
        icon: LucideIcon,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let modern = self.tokens.is_modern_shell();
        // Quick command chrome mirrors Tauri icon buttons, but activation must
        // share the workspace guard so disabled/loading behavior stays browser-like.
        self.workspace_icon_action_button(
            icon,
            14.0,
            rgb(self.tokens.ui.text_muted),
            IconButtonOptions {
                hover_background: Some(self.quick_command_hover_bg()),
                ..IconButtonOptions::opaque_toolbar(
                    if modern { 24.0 } else { 22.0 },
                    if modern {
                        ButtonRadius::Md
                    } else {
                        ButtonRadius::Sm
                    },
                )
            },
            listener,
            cx,
        )
    }

    pub(super) fn quick_command_tooltip_icon_button(
        &self,
        icon: LucideIcon,
        tooltip_id: &'static str,
        tooltip_title: String,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        // Manager actions use the same compact button geometry with an accessible hover label.
        self.quick_command_icon_button(icon, listener, cx)
            .id(tooltip_id)
            .on_mouse_move(
                cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                    this.dispatch(
                        QuickCommandsRequest::Tooltip {
                            id: tooltip_id,
                            label: tooltip_title.clone(),
                            x: f32::from(event.position.x) + 12.0,
                            y: f32::from(event.position.y) + 16.0,
                        },
                        None,
                        cx,
                    );
                }),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                if !*hovered {
                    this.dispatch(QuickCommandsRequest::ClearTooltip(tooltip_id), None, cx);
                }
            }))
    }

    pub(super) fn quick_command_mini_button(
        &self,
        icon: LucideIcon,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        self.workspace_icon_action_button(
            icon,
            12.0,
            rgb(self.tokens.ui.text_muted),
            IconButtonOptions {
                hover_background: Some(self.quick_command_hover_bg()),
                ..IconButtonOptions::opaque_toolbar(18.0, ButtonRadius::Sm)
            },
            listener,
            cx,
        )
    }

    pub(super) fn quick_command_pin_button(
        &self,
        active: bool,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let modern = self.tokens.is_modern_shell();
        let theme = self.tokens.ui;
        self.workspace_icon_action_button(
            LucideIcon::Pin,
            14.0,
            if active {
                rgb(theme.accent)
            } else {
                rgb(theme.text_muted)
            },
            IconButtonOptions {
                background: active
                    .then(|| rgba((theme.accent << 8) | if modern { 0x1f } else { 0x1a })),
                hover_background: Some(self.quick_command_hover_bg()),
                ..IconButtonOptions::opaque_toolbar(
                    if modern { 24.0 } else { 22.0 },
                    if modern {
                        ButtonRadius::Md
                    } else {
                        ButtonRadius::Sm
                    },
                )
            },
            listener,
            cx,
        )
    }

    pub(super) fn quick_command_action_button(
        &self,
        icon: LucideIcon,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let modern = self.tokens.is_modern_shell();
        self.workspace_icon_action_button(
            icon,
            14.0,
            rgb(self.tokens.ui.text_muted),
            IconButtonOptions {
                background: modern
                    .then(|| oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)),
                border: Some(if modern {
                    oxideterm_gpui_ui::control_border_color(&self.tokens)
                } else {
                    rgb(self.tokens.ui.border)
                }),
                hover_background: Some(self.quick_command_hover_bg()),
                ..IconButtonOptions::opaque_toolbar(26.0, ButtonRadius::Md)
            },
            listener,
            cx,
        )
    }

    pub(super) fn quick_command_launcher_run_button(
        &self,
        icon: LucideIcon,
        highlighted: bool,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let modern = self.tokens.is_modern_shell();
        let theme = self.tokens.ui;
        self.workspace_icon_action_button(
            icon,
            13.0,
            if highlighted {
                rgb(theme.accent)
            } else {
                rgba((theme.text_muted << 8) | 0x80)
            },
            IconButtonOptions {
                background: (modern && highlighted).then(|| rgba((theme.accent << 8) | 0x18)),
                hover_background: Some(self.quick_command_hover_bg()),
                ..IconButtonOptions::opaque_toolbar(
                    if modern { 24.0 } else { 22.0 },
                    if modern {
                        ButtonRadius::Md
                    } else {
                        ButtonRadius::Sm
                    },
                )
            },
            listener,
            cx,
        )
    }

    pub(super) fn quick_command_text_button(
        &self,
        label: String,
        enabled: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::Div {
        // Quick command editor actions are visually outline buttons in Tauri
        // even when disabled. Use the shared action wrapper so disabled rows no
        // longer keep local mouse handlers attached.
        oxideterm_gpui_ui::button::toolbar_action_button(
            &self.tokens,
            label,
            None,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: !enabled,
                },
                height: Some(28.0),
                padding_x: Some(10.0),
                text_color: Some(if enabled {
                    rgb(self.tokens.ui.text)
                } else {
                    rgba((self.tokens.ui.text_muted << 8) | 0x80)
                }),
                hover_background: Some(self.quick_command_hover_bg()),
                ..ToolbarButtonOptions::default()
            },
            listener,
        )
    }

    pub(super) fn quick_command_primary_button(
        &self,
        label: String,
        enabled: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::Div {
        let theme = self.tokens.ui;
        if self.tokens.is_modern_shell() {
            return oxideterm_gpui_ui::button::toolbar_action_button(
                &self.tokens,
                label,
                None,
                ToolbarButtonOptions {
                    button: ButtonOptions {
                        variant: if enabled {
                            ButtonVariant::Default
                        } else {
                            ButtonVariant::Outline
                        },
                        size: ButtonSize::Sm,
                        radius: ButtonRadius::Md,
                        disabled: !enabled,
                    },
                    height: Some(30.0),
                    padding_x: Some(14.0),
                    ..ToolbarButtonOptions::default()
                },
                listener,
            );
        }
        self.quick_command_text_button(label, enabled, listener)
            .bg(if enabled {
                rgba((theme.accent << 8) | 0x26)
            } else {
                rgba(0x00000000)
            })
    }
}
