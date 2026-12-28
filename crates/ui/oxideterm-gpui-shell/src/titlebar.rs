//! The workspace title bar sizes its two edges together. Hosts supply native
//! caption controls, draggable space or gateway status, and action bindings.
use crate::chrome::{readable_color, titlebar_button_hover};
use gpui::{AnyElement, Div, Pixels, Rgba, div, prelude::*, px, rgb};
use oxideterm_gpui_ui::button::{ButtonRadius, IconButtonOptions};
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_theme::ThemeTokens;

#[derive(Clone, Copy)]
pub enum TitlebarAction {
    Palette,
    Zen,
    Theme,
}

pub struct TitlebarButton {
    pub action: TitlebarAction,
    pub id: &'static str,
    pub tooltip_id: &'static str,
    pub label_key: &'static str,
    pub shortcut: Option<&'static str>,
    pub icon: LucideIcon,
    pub icon_size: f32,
    pub color: Rgba,
    pub options: IconButtonOptions,
}

#[derive(Clone, Copy)]
pub struct TitlebarStyle {
    pub text: u32,
    pub button_size: f32,
    pub button_padding: f32,
}

impl TitlebarStyle {
    pub fn new(tokens: &ThemeTokens) -> Self {
        let theme = tokens.ui;
        Self {
            text: readable_color(theme.shell_bg(), theme.text_muted, theme.text),
            button_size: (tokens.metrics.titlebar_height - 6.0).min(28.0),
            button_padding: tokens.spacing.one / 2.0,
        }
    }
}

pub struct WorkspaceTitlebar {
    pub style: TitlebarStyle,
    pub background: Rgba,
    pub divider: Rgba,
    pub blur: Option<Pixels>,
    pub actions_on_left: bool,
    /// None means the user has not assigned a light/dark scheme.
    pub dark_scheme: Option<bool>,
    pub left_controls: Option<(f32, AnyElement)>,
    pub right_controls: Option<(f32, AnyElement)>,
    pub left_fill: AnyElement,
    pub right_fill: AnyElement,
    /// Optional tab strip merged directly into the titlebar in Modern mode so
    /// the top chrome collapses from two stacked bars into one unified row.
    pub center_tabs: Option<AnyElement>,
    /// Target X coordinate (in logical px) of the rounded workbench sheet's left
    /// edge when a docked left sidebar is open in Modern mode, so the first tab
    /// pill aligns flush with the workbench below on wide viewports (`>= 960px`).
    pub center_tabs_leading_align: Option<f32>,
    /// Keep the host's exit animation mounted even when the count reaches zero.
    pub background_tasks: Option<(usize, AnyElement)>,
    /// Compact privacy status indicator rendered only while Privacy Mode,
    /// Privacy Curtain, or screen-capture protection is active.
    pub privacy_indicator: Option<(f32, AnyElement)>,
    /// Single toolbar button toggling floating sidebar mode for both sides.
    pub floating_toggle: Option<(f32, AnyElement)>,
    /// Physical [left, right] sidebar toggles shown on their matching edges
    /// only when that side is floating or hidden.
    pub sidebar_toggles: [Option<(f32, AnyElement)>; 2],
}

impl WorkspaceTitlebar {
    /// Width of the left titlebar column when merged tabs align directly with
    /// the docked left sidebar's straight vertical edge.
    fn aligned_leading_width(&self, tokens: &ThemeTokens, viewport_width: f32) -> Option<f32> {
        let Some(edge) = self.center_tabs_leading_align else {
            return None;
        };
        if self.center_tabs.is_none() || viewport_width < 960.0 {
            return None;
        }
        if !self.actions_on_left {
            return Some(edge);
        }
        let TitlebarStyle {
            button_size,
            button_padding,
            ..
        } = self.style;
        let left_controls_width = self.left_controls.as_ref().map_or(0.0, |v| v.0);
        let action_button_width = button_size + button_padding * 2.0;
        let rail_edge_inset =
            (tokens.metrics.activity_bar_width - action_button_width).max(0.0) / 2.0;
        let left_toggle = &self.sidebar_toggles[0];
        const GROUP_SEPARATOR_WIDTH: f32 = 9.0;
        let left_toggle_edge_inset = if left_toggle.is_some() && left_controls_width == 0.0 {
            rail_edge_inset
        } else {
            0.0
        };
        let left_toggle_width = left_toggle.as_ref().map_or(0.0, |(w, _)| {
            *w + left_toggle_edge_inset + GROUP_SEPARATOR_WIDTH
        });
        let floating_toggle_width = self.floating_toggle.as_ref().map_or(0.0, |(w, _)| *w);
        // CommandPalette, ZenMode, and Theme (3 buttons) plus optional floating toggle.
        let actions_width = action_button_width * 3.0 + floating_toggle_width;
        const MIN_ALIGNED_SCOPE_WIDTH: f32 = 72.0;
        let min_aligned_leading = left_controls_width
            + left_toggle_width
            + MIN_ALIGNED_SCOPE_WIDTH
            + actions_width
            + 16.0;
        (edge >= min_aligned_leading).then_some(edge)
    }

    /// True when merged tabs start flush with the docked left sidebar edge.
    pub fn leading_tabs_aligned(&self, tokens: &ThemeTokens, viewport_width: f32) -> bool {
        self.aligned_leading_width(tokens, viewport_width).is_some()
    }

    pub fn render(
        self,
        tokens: &ThemeTokens,
        viewport_width: f32,
        scope: impl FnOnce(f32, u32, u32) -> Option<AnyElement>,
        mut bind: impl FnMut(Div, TitlebarButton) -> AnyElement,
    ) -> Div {
        use TitlebarAction::*;
        let buttons = [
            (
                Palette,
                "titlebar-command-palette-button",
                "titlebar-command-palette",
                "command_palette.title",
                Some("app.commandPalette"),
                LucideIcon::Search,
            ),
            (
                Zen,
                "titlebar-zen-button",
                "titlebar-zen",
                "sidebar.actions.enter_zen",
                Some("app.zenMode"),
                LucideIcon::EyeOff,
            ),
            (
                Theme,
                "titlebar-theme-button",
                "titlebar-theme-toggle",
                match self.dark_scheme {
                    None => "settings_view.appearance.configure_schemes",
                    Some(true) => "sidebar.tooltips.switch_to_light",
                    Some(false) => "sidebar.tooltips.switch_to_dark",
                },
                None,
                if self.dark_scheme == Some(true) {
                    LucideIcon::Moon
                } else {
                    LucideIcon::Sun
                },
            ),
        ];
        let TitlebarStyle {
            text,
            button_size,
            button_padding,
        } = self.style;
        let left_controls_width = self.left_controls.as_ref().map_or(0.0, |v| v.0);
        let right_controls_width = self.right_controls.as_ref().map_or(0.0, |v| v.0);
        let action_button_width = button_size + button_padding * 2.0;
        let background_width = match &self.background_tasks {
            Some((count, _)) if *count > 0 => {
                action_button_width
                    + (count.ilog10() + 1) as f32 * tokens.metrics.titlebar_label_font_size
            }
            _ => 0.0,
        };
        let privacy_indicator_width = self.privacy_indicator.as_ref().map_or(0.0, |(w, _)| *w);
        let aligned_leading_width = self.aligned_leading_width(tokens, viewport_width);
        let actions_on_left = self.actions_on_left;
        // Align the outermost action with the activity rail unless caption controls intervene.
        let rail_edge_inset =
            (tokens.metrics.activity_bar_width - action_button_width).max(0.0) / 2.0;
        let [left_toggle, right_toggle] = self.sidebar_toggles;
        // 1px vertical hairline with 4px horizontal margin on each side.
        const GROUP_SEPARATOR_WIDTH: f32 = 9.0;
        let left_toggle_edge_inset = if left_toggle.is_some() && left_controls_width == 0.0 {
            rail_edge_inset
        } else {
            0.0
        };
        let right_toggle_edge_inset = if right_toggle.is_some() && right_controls_width == 0.0 {
            rail_edge_inset
        } else {
            0.0
        };
        let merged_tabs = self.center_tabs;
        let actions_in_merged_left = merged_tabs.is_some() && actions_on_left;
        let actions_leading_inset = if actions_on_left
            && !actions_in_merged_left
            && left_controls_width == 0.0
            && left_toggle.is_none()
        {
            rail_edge_inset
        } else {
            0.0
        };
        let actions_trailing_inset =
            if !actions_on_left && right_controls_width == 0.0 && right_toggle.is_none() {
                rail_edge_inset
            } else {
                0.0
            };
        let floating_toggle_width = self.floating_toggle.as_ref().map_or(0.0, |(w, _)| *w);
        let actions_width = action_button_width * buttons.len() as f32
            + floating_toggle_width
            + actions_leading_inset
            + actions_trailing_inset;
        let left_toggle_width = left_toggle.as_ref().map_or(0.0, |(w, _)| {
            *w + left_toggle_edge_inset
                + if actions_on_left {
                    GROUP_SEPARATOR_WIDTH
                } else {
                    0.0
                }
        });
        let right_toggle_width = right_toggle.as_ref().map_or(0.0, |(w, _)| {
            *w + right_toggle_edge_inset
                + if !actions_on_left {
                    GROUP_SEPARATOR_WIDTH
                } else {
                    0.0
                }
        });
        let left_min_width = left_controls_width
            + left_toggle_width
            + if actions_on_left { actions_width } else { 0.0 };
        let right_min_width = right_controls_width
            + privacy_indicator_width
            + background_width
            + right_toggle_width
            + if actions_on_left { 0.0 } else { actions_width };
        let side_min_width = left_min_width.max(right_min_width);
        let scope_available_width = if let Some(leading_w) = aligned_leading_width {
            let reserved = left_controls_width
                + left_toggle_width
                + if actions_in_merged_left {
                    actions_width + 12.0
                } else {
                    0.0
                }
                + 12.0;
            (leading_w - reserved).clamp(64.0, 260.0)
        } else if merged_tabs.is_some() {
            (viewport_width * 0.22).clamp(110.0, 220.0)
        } else {
            viewport_width - side_min_width * 2.0 - tokens.spacing.two * 2.0
        };
        let trigger = scope(
            scope_available_width,
            text,
            titlebar_button_hover(tokens.ui.shell_bg()),
        );
        let (left_min, right_min) = if trigger.is_some() {
            (side_min_width, side_min_width)
        } else {
            (left_min_width, right_min_width)
        };

        let floating_toggle = self.floating_toggle.map(|(_, button)| button);
        let actions = div()
            .flex_none()
            .flex()
            .items_center()
            .when(actions_leading_inset > 0.0, |row| {
                row.pl(px(actions_leading_inset))
            })
            .when(actions_trailing_inset > 0.0, |row| {
                row.pr(px(actions_trailing_inset))
            })
            .children(floating_toggle)
            .children(buttons.into_iter().map(
                |(action, id, tooltip_id, label_key, shortcut, icon)| {
                    bind(
                        div().flex_none().px(px(button_padding)),
                        TitlebarButton {
                            action,
                            id,
                            tooltip_id,
                            label_key,
                            shortcut,
                            icon,
                            icon_size: tokens.metrics.sidebar_action_icon_size,
                            color: rgb(text),
                            options: IconButtonOptions::opaque_toolbar(
                                button_size,
                                ButtonRadius::Md,
                            ),
                        },
                    )
                },
            ));
        let divider = self.divider;
        let group_separator = move || {
            div()
                .flex_none()
                .w(px(1.0))
                .h(px(14.0))
                .mx(px(4.0))
                .bg(divider)
        };
        let left_toggle_slot = left_toggle.map(|(_, toggle)| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .when(left_toggle_edge_inset > 0.0, |row| {
                    row.pl(px(left_toggle_edge_inset))
                })
                .child(toggle)
                .when(actions_on_left, |row| row.child(group_separator()))
        });
        let right_toggle_slot = right_toggle.map(|(_, toggle)| {
            div()
                .flex_none()
                .flex()
                .items_center()
                .when(!actions_on_left, |row| row.child(group_separator()))
                .child(toggle)
                .when(right_toggle_edge_inset > 0.0, |row| {
                    row.pr(px(right_toggle_edge_inset))
                })
        });
        let (left_actions, right_actions) = if actions_on_left {
            (Some(actions), None)
        } else {
            (None, Some(actions))
        };
        if let Some(tabs) = merged_tabs {
            // Modern unified top bar: traffic lights / left caption + scope pill +
            // live tab strip + guaranteed drag handle + workspace actions in ONE row.
            // On Windows / right-caption Linux (`actions_on_left`), tuck workspace
            // actions into the left column above the sidebar so the right side stays
            // clear for window controls and the tab strip gets the extra width.
            let scope_leading_pad = if left_controls_width == 0.0 && left_toggle_width == 0.0 {
                8.0
            } else {
                4.0
            };
            let left_cluster = if let Some(leading_w) = aligned_leading_width {
                // Match the docked left navigation column so the first tab starts
                // past the workbench sheet's 12px top-left corner. When no scope
                // trigger is shown (0 tabs), anchor Windows actions to the left
                // instead of floating them at the far end of an empty bar.
                let has_trigger = trigger.is_some();
                let (leading_actions, trailing_actions) = if has_trigger {
                    (None, left_actions)
                } else {
                    (left_actions, None)
                };
                div()
                    .flex_none()
                    .w(px(leading_w))
                    .h_full()
                    .overflow_hidden()
                    .flex()
                    .items_center()
                    .children(self.left_controls.map(|(_, controls)| controls))
                    .children(left_toggle_slot)
                    .when_some(trigger, |row, scope_el| {
                        row.child(div().flex_none().pl(px(scope_leading_pad)).child(scope_el))
                    })
                    .when_some(leading_actions, |row, actions_el| {
                        row.child(
                            div()
                                .flex_none()
                                .pl(px(scope_leading_pad))
                                .child(actions_el),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .child(self.left_fill),
                    )
                    .children(trailing_actions)
            } else {
                let has_left_actions = left_actions.is_some();
                div()
                    .flex_none()
                    .h_full()
                    .flex()
                    .items_center()
                    .children(self.left_controls.map(|(_, controls)| controls))
                    .children(left_toggle_slot)
                    .when_some(trigger, |row, scope_el| {
                        row.child(div().flex_none().pl(px(scope_leading_pad)).child(scope_el))
                            .when(!has_left_actions, |row| row.child(group_separator()))
                    })
                    .when_some(left_actions, |row, actions_el| {
                        row.child(div().flex_none().pl(px(4.0)).child(actions_el))
                            .child(group_separator())
                    })
            };
            return div()
                .w_full()
                .h(px(tokens
                    .metrics
                    .titlebar_height
                    .max(tokens.metrics.tabbar_height)))
                .flex()
                .flex_row()
                .items_center()
                .when_some(self.blur, |bar, radius| bar.backdrop_blur(radius))
                .bg(self.background)
                .text_size(px(tokens.metrics.titlebar_label_font_size))
                .text_color(rgb(text))
                .child(left_cluster)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .child(tabs),
                )
                .child(
                    div()
                        .flex_none()
                        .w(px(20.0))
                        .h_full()
                        .flex()
                        .child(self.right_fill),
                )
                .child(
                    div()
                        .flex_none()
                        .h_full()
                        .flex()
                        .items_center()
                        .children(self.privacy_indicator.map(|(_, badge)| badge))
                        .children(self.background_tasks.map(|(_, tasks)| tasks))
                        .children(right_actions)
                        .children(right_toggle_slot)
                        .children(self.right_controls.map(|(_, controls)| controls)),
                );
        }

        div()
            .w_full()
            .h(px(tokens.metrics.titlebar_height))
            .flex()
            .flex_row()
            .items_center()
            .when_some(self.blur, |bar, radius| bar.backdrop_blur(radius))
            .bg(self.background)
            .when(!tokens.is_modern_shell(), |bar| {
                bar.border_b_1().border_color(self.divider)
            })
            .text_size(px(tokens.metrics.titlebar_label_font_size))
            .text_color(rgb(text))
            // Equal side regions center the selector, even with asymmetric native controls.
            .child(
                div()
                    .flex_1()
                    .min_w(px(left_min))
                    .h_full()
                    .flex()
                    .items_center()
                    .children(self.left_controls.map(|(_, controls)| controls))
                    .children(left_toggle_slot)
                    .children(left_actions)
                    .child(self.left_fill),
            )
            .children(trigger)
            .child(
                div()
                    .flex_1()
                    .min_w(px(right_min))
                    .h_full()
                    .flex()
                    .items_center()
                    .child(self.right_fill)
                    .children(self.privacy_indicator.map(|(_, badge)| badge))
                    .children(self.background_tasks.map(|(_, tasks)| tasks))
                    .children(right_actions)
                    .children(right_toggle_slot)
                    .children(self.right_controls.map(|(_, controls)| controls)),
            )
    }
}
