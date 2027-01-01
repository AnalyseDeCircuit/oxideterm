// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{prelude::*, *};
use oxideterm_gpui_command_sender::toolbar::TERMINAL_COMMAND_BAR_POPOVER_BOTTOM;
use oxideterm_gpui_terminal::TerminalPane;
use oxideterm_gpui_ui::{
    SurfaceKind, SurfaceOptions, SurfacePadding, context_menu::context_menu_event_boundary,
    icons::LucideIcon, scroll::ScrollableElement, semantic_surface,
};
use oxideterm_i18n::I18n;
use oxideterm_settings::{
    GLOBAL_HIGHLIGHT_RULE_SET_ID, TerminalSettings, TerminalTimestampPrecision,
};
use oxideterm_terminal::{
    TERMINAL_EMULATION_MODES, TERMINAL_ENCODINGS, TerminalEmulationMode, TerminalEncoding,
};
use oxideterm_theme::ThemeTokens;
use oxideterm_workspace::PaneId;
use std::rc::Rc;
// Hallmark · pre-emit critique: P4 H5 E4 S5 R5 V4
const TERMINAL_OPTIONS_POPOVER_WIDTH: f32 = 284.0;
const TERMINAL_OPTIONS_POPOVER_BOTTOM: f32 = TERMINAL_COMMAND_BAR_POPOVER_BOTTOM;
const TERMINAL_OPTIONS_LIST_MAX_HEIGHT: f32 = 164.0;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum TerminalOptionsPopoverPage {
    #[default]
    Closed,
    Main,
    Highlight,
    Encoding,
    Emulation,
}

#[derive(Default)]
pub struct OptionsState {
    pub page: TerminalOptionsPopoverPage,
}
#[derive(Clone)]
pub enum OptionsAction {
    Timestamps,
    TimestampPrecision(TerminalTimestampPrecision),
    LineNumbers,
    LongLine,
    CommandOutline,
    Encoding(TerminalEncoding),
    Emulation(TerminalEmulationMode),
    TermType(Option<String>),
    ReconnectWithTerm,
    Page(TerminalOptionsPopoverPage),
    Triggers(PaneId),
    Integration,
    InheritRules,
    Rules(String),
    SaveRules,
    ResetRules,
    Manage,
    Semantic,
    Context,
    Selection,
    InheritSelection,
}
pub struct OptionsMenu<'a> {
    pub tokens: ThemeTokens,
    pub i18n: &'a I18n,
    pub state: &'a OptionsState,
    pub settings: &'a TerminalSettings,
    pub pane: Option<Entity<TerminalPane>>,
    pub pane_id: Option<PaneId>,
    pub anchor_right: Option<f32>,
    pub timestamps: bool,
    pub timestamp_precision: TerminalTimestampPrecision,
    pub line_numbers: bool,
    pub long_line: bool,
    pub command_outline: bool,
    pub encoding: Option<TerminalEncoding>,
    pub emulation: Option<TerminalEmulationMode>,
    pub term_type: Option<String>,
    pub term_type_pending_reconnect: bool,
    pub can_reconnect_with_term: bool,
    pub remote: bool,
    pub pending: bool,
    pub saved: bool,
    pub summary: String,
    pub separator: &'a dyn Fn() -> AnyElement,
    pub dispatch: Rc<dyn Fn(OptionsAction, &mut Window, &mut App)>,
}
impl OptionsMenu<'_> {
    pub fn render(&self, cx: &App) -> AnyElement {
        match self.state.page {
            TerminalOptionsPopoverPage::Closed => div().into_any_element(),
            TerminalOptionsPopoverPage::Main => self.render_terminal_view_menu_popover(),
            TerminalOptionsPopoverPage::Highlight => self.render_terminal_highlight_popover(cx),
            TerminalOptionsPopoverPage::Encoding => self.render_terminal_encoding_popover(),
            TerminalOptionsPopoverPage::Emulation => self.render_terminal_emulation_popover(),
        }
    }
    fn listener(
        &self,
        action: OptionsAction,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<> {
        let dispatch = self.dispatch.clone();
        move |_, window, cx| {
            dispatch(action.clone(), window, cx);
            cx.stop_propagation();
        }
    }
    fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
        svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }
    fn render_terminal_view_menu_popover(&self) -> AnyElement {
        let theme = self.tokens.ui;
        let timestamps_active = self.timestamps;
        let timestamp_precision = self.timestamp_precision;
        let line_numbers_active = self.line_numbers;
        let long_line_view_active = self.long_line;
        let highlight_summary = self.summary.clone();
        let active_pane_id = self.pane_id;
        let can_configure_remote_integration = self.remote;
        let remote_integration_pending = self.pending;
        let anchor_left = self
            .anchor_right
            .map(|right| (right - TERMINAL_OPTIONS_POPOVER_WIDTH).max(12.0));

        let section_label = |title: String| {
            div()
                .px(px(8.0))
                .pt(px(5.0))
                .pb(px(3.0))
                .text_size(px(10.5))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(theme.text_muted))
                .child(title)
        };

        let mut popover = context_menu_event_boundary({
            let panel = semantic_surface(
                &self.tokens,
                SurfaceOptions::new(SurfaceKind::ElevatedPopover).padding(SurfacePadding::None),
            )
            .absolute()
            .bottom(px(TERMINAL_OPTIONS_POPOVER_BOTTOM))
            .w(px(TERMINAL_OPTIONS_POPOVER_WIDTH))
            .p(px(6.0))
            .text_size(px(12.0))
            .flex()
            .flex_col();
            if let Some(left) = anchor_left {
                panel.left(px(left))
            } else {
                panel.right(px(12.0))
            }
        })
        .child(section_label(
            self.i18n.t("terminal.view_menu.section_view"),
        ))
        .child(
            div()
                .h(px(32.0))
                .w_full()
                .px(px(8.0))
                .rounded(px(self.tokens.radii.md))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .cursor_pointer()
                .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .min_w(px(0.0))
                        .text_color(rgb(theme.text))
                        .child(Self::render_lucide_icon(
                            LucideIcon::Clock,
                            13.0,
                            rgb(if timestamps_active {
                                theme.accent
                            } else {
                                theme.text_muted
                            }),
                        ))
                        .child(
                            div()
                                .truncate()
                                .child(self.i18n.t("terminal.view_menu.timestamps")),
                        ),
                )
                .child(oxideterm_gpui_ui::switch::switch(
                    &self.tokens,
                    "terminal-view-menu-timestamps-switch",
                    "",
                    timestamps_active,
                ))
                .on_mouse_down(MouseButton::Left, self.listener(OptionsAction::Timestamps)),
        )
        .when(timestamps_active, |popover| {
            let modern = self.tokens.is_modern_shell();
            let track_radius = if modern {
                self.tokens.radii.modern_scaled(8.0, 9.0)
            } else {
                self.tokens.radii.sm
            };
            let pill_radius = if modern {
                self.tokens.radii.modern_scaled(6.0, 7.0)
            } else {
                self.tokens.radii.xs
            };
            let options = [
                (TerminalTimestampPrecision::Minutes, "HH:MM"),
                (TerminalTimestampPrecision::Seconds, "HH:MM:SS"),
                (TerminalTimestampPrecision::Milliseconds, "HH:MM:SS.mmm"),
            ];
            popover.child(
                div().px(px(8.0)).pb(px(4.0)).child(
                    div()
                        .w_full()
                        .p(px(2.0))
                        .rounded(px(track_radius))
                        .bg(if modern {
                            oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
                        } else {
                            rgb(theme.bg_sunken)
                        })
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .children(options.into_iter().map(|(precision, label)| {
                            let selected = timestamp_precision == precision;
                            div()
                                .flex_1()
                                .h(px(22.0))
                                .px(px(4.0))
                                .rounded(px(pill_radius))
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .font_features(oxideterm_gpui_ui::tabular_nums_features())
                                .text_size(px(10.5))
                                .font_weight(if selected {
                                    gpui::FontWeight::SEMIBOLD
                                } else {
                                    gpui::FontWeight::NORMAL
                                })
                                .text_color(if selected {
                                    rgb(theme.accent)
                                } else {
                                    rgb(theme.text_muted)
                                })
                                .when(selected, |pill| pill.bg(rgba((theme.accent << 8) | 0x1f)))
                                .when(!selected, |pill| {
                                    pill.hover(|pill| {
                                        pill.bg(rgba((theme.bg_hover << 8) | 0x99))
                                            .text_color(rgb(theme.text))
                                    })
                                })
                                .child(label)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    self.listener(OptionsAction::TimestampPrecision(precision)),
                                )
                        })),
                ),
            )
        })
        .child(
            div()
                .h(px(32.0))
                .w_full()
                .px(px(8.0))
                .rounded(px(self.tokens.radii.md))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .cursor_pointer()
                .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .min_w(px(0.0))
                        .text_color(rgb(theme.text))
                        .child(Self::render_lucide_icon(
                            LucideIcon::Hash,
                            13.0,
                            rgb(if line_numbers_active {
                                theme.accent
                            } else {
                                theme.text_muted
                            }),
                        ))
                        .child(
                            div()
                                .truncate()
                                .child(self.i18n.t("terminal.view_menu.line_numbers")),
                        ),
                )
                .child(oxideterm_gpui_ui::switch::switch(
                    &self.tokens,
                    "terminal-view-menu-line-numbers-switch",
                    "",
                    line_numbers_active,
                ))
                .on_mouse_down(MouseButton::Left, self.listener(OptionsAction::LineNumbers)),
        )
        .child(
            div()
                .h(px(32.0))
                .w_full()
                .px(px(8.0))
                .rounded(px(self.tokens.radii.md))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .cursor_pointer()
                .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .min_w(px(0.0))
                        .text_color(rgb(theme.text))
                        .child(Self::render_lucide_icon(
                            LucideIcon::ArrowLeftRight,
                            13.0,
                            rgb(if long_line_view_active {
                                theme.accent
                            } else {
                                theme.text_muted
                            }),
                        ))
                        .child(
                            div()
                                .truncate()
                                .child(self.i18n.t("terminal.view_menu.long_line")),
                        ),
                )
                .child(oxideterm_gpui_ui::switch::switch(
                    &self.tokens,
                    "terminal-view-menu-long-line-switch",
                    "",
                    long_line_view_active,
                ))
                .on_mouse_down(MouseButton::Left, self.listener(OptionsAction::LongLine)),
        )
        .child(
            div()
                .h(px(32.0))
                .w_full()
                .px(px(8.0))
                .rounded(px(self.tokens.radii.md))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .cursor_pointer()
                .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .min_w(px(0.0))
                        .text_color(rgb(theme.text))
                        .child(Self::render_lucide_icon(
                            LucideIcon::ListTree,
                            13.0,
                            rgb(if self.command_outline {
                                theme.accent
                            } else {
                                theme.text_muted
                            }),
                        ))
                        .child(
                            div()
                                .truncate()
                                .child(self.i18n.t("terminal.view_menu.command_outline")),
                        ),
                )
                .child(oxideterm_gpui_ui::switch::switch(
                    &self.tokens,
                    "terminal-view-menu-command-outline-switch",
                    "",
                    self.command_outline,
                ))
                .on_mouse_down(
                    MouseButton::Left,
                    self.listener(OptionsAction::CommandOutline),
                ),
        );

        if let Some(encoding) = self.encoding {
            popover = popover.child(
                div()
                    .h(px(32.0))
                    .w_full()
                    .px(px(8.0))
                    .rounded(px(self.tokens.radii.md))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .min_w(px(0.0))
                            .text_color(rgb(theme.text))
                            .child(Self::render_lucide_icon(
                                LucideIcon::FileCode,
                                13.0,
                                rgb(if encoding.is_utf8() {
                                    theme.text_muted
                                } else {
                                    theme.accent
                                }),
                            ))
                            .child(
                                div().truncate().child(
                                    self.i18n.t("terminal.command_selection.encoding_submenu"),
                                ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .flex_none()
                            .child(
                                div()
                                    .max_w(px(110.0))
                                    .truncate()
                                    .text_size(px(11.0))
                                    .text_color(rgb(theme.text_muted))
                                    .child(encoding.display_name()),
                            )
                            .child(Self::render_lucide_icon(
                                LucideIcon::ChevronRight,
                                13.0,
                                rgb(theme.text_muted),
                            )),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        self.listener(OptionsAction::Page(TerminalOptionsPopoverPage::Encoding)),
                    ),
            );
        }

        if let Some(emulation) = self.emulation {
            let emulation_label = self.emulation_mode_label(emulation);
            let highlight_active =
                emulation != TerminalEmulationMode::Auto || self.term_type_pending_reconnect;
            popover = popover.child(
                div()
                    .h(px(32.0))
                    .w_full()
                    .px(px(8.0))
                    .rounded(px(self.tokens.radii.md))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .min_w(px(0.0))
                            .text_color(rgb(theme.text))
                            .child(Self::render_lucide_icon(
                                LucideIcon::Terminal,
                                13.0,
                                rgb(if highlight_active {
                                    theme.accent
                                } else {
                                    theme.text_muted
                                }),
                            ))
                            .child(
                                div()
                                    .truncate()
                                    .child(self.i18n.t("terminal.view_menu.emulation_submenu")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .flex_none()
                            .child(
                                div()
                                    .max_w(px(110.0))
                                    .truncate()
                                    .text_size(px(11.0))
                                    .text_color(rgb(if self.term_type_pending_reconnect {
                                        theme.accent
                                    } else {
                                        theme.text_muted
                                    }))
                                    .child(emulation_label),
                            )
                            .child(Self::render_lucide_icon(
                                LucideIcon::ChevronRight,
                                13.0,
                                rgb(theme.text_muted),
                            )),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        self.listener(OptionsAction::Page(TerminalOptionsPopoverPage::Emulation)),
                    ),
            );
        }

        popover = popover
            .child((self.separator)())
            .child(section_label(
                self.i18n.t("terminal.view_menu.section_rules"),
            ))
            .child(
                div()
                    .h(px(32.0))
                    .w_full()
                    .px(px(8.0))
                    .rounded(px(self.tokens.radii.md))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.0))
                    .cursor_pointer()
                    .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .min_w(px(0.0))
                            .text_color(rgb(theme.text))
                            .child(Self::render_lucide_icon(
                                LucideIcon::Hash,
                                13.0,
                                rgb(theme.text_muted),
                            ))
                            .child(
                                div()
                                    .truncate()
                                    .child(self.i18n.t("terminal.highlight_override.title")),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(4.0))
                            .flex_none()
                            .child(
                                div()
                                    .max_w(px(110.0))
                                    .truncate()
                                    .text_size(px(11.0))
                                    .text_color(rgb(theme.text_muted))
                                    .child(highlight_summary),
                            )
                            .child(Self::render_lucide_icon(
                                LucideIcon::ChevronRight,
                                13.0,
                                rgb(theme.text_muted),
                            )),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        self.listener(OptionsAction::Page(TerminalOptionsPopoverPage::Highlight)),
                    ),
            );

        if let Some(pane_id) = active_pane_id {
            popover =
                popover.child(
                    div()
                        .h(px(32.0))
                        .w_full()
                        .px(px(8.0))
                        .rounded(px(self.tokens.radii.md))
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap(px(8.0))
                        .cursor_pointer()
                        .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(8.0))
                                .min_w(px(0.0))
                                .text_color(rgb(theme.text))
                                .child(Self::render_lucide_icon(
                                    LucideIcon::Activity,
                                    13.0,
                                    rgb(theme.text_muted),
                                ))
                                .child(div().truncate().child(
                                    self.i18n.t("terminal.command_selection.manage_triggers"),
                                )),
                        )
                        .child(Self::render_lucide_icon(
                            LucideIcon::ExternalLink,
                            12.0,
                            rgb(theme.text_muted),
                        ))
                        .on_mouse_down(
                            MouseButton::Left,
                            self.listener(OptionsAction::Triggers(pane_id)),
                        ),
                );
        }

        if can_configure_remote_integration {
            popover =
                popover.child((self.separator)()).child(
                    div()
                        .h(px(32.0))
                        .w_full()
                        .px(px(8.0))
                        .rounded(px(self.tokens.radii.md))
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .when(!remote_integration_pending, |row| {
                            row.cursor_pointer()
                                .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    self.listener(OptionsAction::Integration),
                                )
                        })
                        .when(remote_integration_pending, |row| row.opacity(0.55))
                        .child(Self::render_lucide_icon(
                            LucideIcon::FolderSync,
                            13.0,
                            rgb(theme.text_muted),
                        ))
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .truncate()
                                .text_color(rgb(theme.text))
                                .child(self.i18n.t(
                                    "settings_view.connections.shell_integration.toolbar_action",
                                )),
                        ),
                );
        }

        popover.into_any_element()
    }

    fn render_section_label(&self, title: String) -> Div {
        div()
            .px(px(8.0))
            .pt(px(5.0))
            .pb(px(3.0))
            .text_size(px(10.5))
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(title)
    }

    fn render_subpage_popover(&self, title: String, body: impl IntoElement) -> AnyElement {
        let theme = self.tokens.ui;
        let anchor_left = self
            .anchor_right
            .map(|right| (right - TERMINAL_OPTIONS_POPOVER_WIDTH).max(12.0));
        context_menu_event_boundary({
            let popover = semantic_surface(
                &self.tokens,
                SurfaceOptions::new(SurfaceKind::ElevatedPopover).padding(SurfacePadding::None),
            )
            .absolute()
            .bottom(px(TERMINAL_OPTIONS_POPOVER_BOTTOM))
            .w(px(TERMINAL_OPTIONS_POPOVER_WIDTH))
            .p(px(6.0))
            .text_size(px(12.0))
            .flex()
            .flex_col();
            if let Some(left) = anchor_left {
                popover.left(px(left))
            } else {
                popover.right(px(12.0))
            }
        })
        .child(
            div()
                .px(px(2.0))
                .py(px(3.0))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .h(px(24.0))
                        .px(px(6.0))
                        .rounded(px(self.tokens.radii.sm))
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .cursor_pointer()
                        .text_size(px(12.0))
                        .text_color(rgb(theme.text_muted))
                        .hover(|btn| {
                            btn.bg(rgba((theme.bg_hover << 8) | 0xb3))
                                .text_color(rgb(theme.text))
                        })
                        .child(Self::render_lucide_icon(
                            LucideIcon::ChevronLeft,
                            13.0,
                            rgb(theme.text_muted),
                        ))
                        .child(self.i18n.t("terminal.view_menu.back"))
                        .on_mouse_down(
                            MouseButton::Left,
                            self.listener(OptionsAction::Page(TerminalOptionsPopoverPage::Main)),
                        ),
                )
                .child(
                    div()
                        .px(px(4.0))
                        .truncate()
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(theme.text))
                        .child(title),
                ),
        )
        .child((self.separator)())
        .child(body)
        .into_any_element()
    }

    fn render_switch_row(
        &self,
        switch_id: &'static str,
        icon: LucideIcon,
        label: String,
        checked: bool,
        trailing: Option<AnyElement>,
        action: OptionsAction,
    ) -> Div {
        let theme = self.tokens.ui;
        div()
            .h(px(32.0))
            .w_full()
            .px(px(8.0))
            .rounded(px(self.tokens.radii.md))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .cursor_pointer()
            .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .flex_1()
                    .min_w(px(0.0))
                    .text_color(rgb(theme.text))
                    .child(Self::render_lucide_icon(
                        icon,
                        13.0,
                        rgb(if checked {
                            theme.accent
                        } else {
                            theme.text_muted
                        }),
                    ))
                    .child(div().truncate().child(label)),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .flex_none()
                    .when_some(trailing, |el, extra| el.child(extra))
                    .child(oxideterm_gpui_ui::switch::switch(
                        &self.tokens,
                        switch_id,
                        "",
                        checked,
                    )),
            )
            .on_mouse_down(MouseButton::Left, self.listener(action))
    }

    fn render_terminal_highlight_popover(&self, cx: &App) -> AnyElement {
        let theme = self.tokens.ui;
        let active_pane = self.pane.as_ref();
        let session_rule_set_id = active_pane.as_ref().and_then(|pane| {
            pane.read(cx)
                .session_highlight_rule_set_id()
                .map(str::to_string)
        });
        let command_context_highlighting_enabled = active_pane
            .as_ref()
            .is_some_and(|pane| pane.read(cx).command_context_highlighting_enabled());
        let selection_highlighting_enabled = active_pane
            .as_ref()
            .is_some_and(|pane| pane.read(cx).selection_highlighting_enabled());
        let selection_highlighting_overridden = active_pane
            .as_ref()
            .is_some_and(|pane| pane.read(cx).selection_highlighting_overridden());
        let semantic_coloring_enabled = active_pane
            .as_ref()
            .is_some_and(|pane| pane.read(cx).semantic_coloring_enabled());
        let connection_rule_set_id = active_pane.as_ref().and_then(|pane| {
            pane.read(cx)
                .preference_overrides_snapshot()
                .highlight_rule_set_id
        });
        let settings = self.settings;

        let selection_reset = selection_highlighting_overridden.then(|| {
            let reset_label = self.i18n.t("terminal.highlight_override.use_inherited");
            let tokens = self.tokens;
            div()
                .id("terminal-highlight-selection-reset")
                .size(px(22.0))
                .rounded(px(self.tokens.radii.sm))
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|btn| btn.bg(rgba((theme.bg_hover << 8) | 0xff)))
                .tooltip(move |_, cx| {
                    oxideterm_gpui_ui::tooltip::tooltip_view(tokens, reset_label.clone(), None, cx)
                })
                .child(Self::render_lucide_icon(
                    LucideIcon::RotateCcw,
                    12.0,
                    rgb(theme.text_muted),
                ))
                .on_mouse_down(
                    MouseButton::Left,
                    self.listener(OptionsAction::InheritSelection),
                )
                .into_any_element()
        });

        let mut choices = div()
            .id("terminal-options-highlight-rules-scroll")
            .w_full()
            .max_h(px(TERMINAL_OPTIONS_LIST_MAX_HEIGHT))
            .flex()
            .flex_col();
        choices = choices.child(self.terminal_highlight_choice_row(
            self.i18n.t("terminal.highlight_override.use_inherited"),
            session_rule_set_id.is_none(),
            self.listener(OptionsAction::InheritRules),
        ));

        let global_name = settings
            .default_highlight_rule_set_name()
            .map(str::to_string)
            .unwrap_or_else(|| {
                self.i18n
                    .t("settings_view.terminal.highlight_rules.rule_set_global_base")
            });
        choices = choices.child(
            self.terminal_highlight_choice_row(
                self.i18n
                    .t("terminal.highlight_override.use_global_for_session")
                    .replace("{{name}}", &global_name),
                session_rule_set_id.as_deref() == Some(GLOBAL_HIGHLIGHT_RULE_SET_ID),
                self.listener(OptionsAction::Rules(
                    GLOBAL_HIGHLIGHT_RULE_SET_ID.to_string(),
                )),
            ),
        );

        for rule_set in &settings.highlight_rule_sets {
            let id = rule_set.id.clone();
            choices = choices.child(self.terminal_highlight_choice_row(
                rule_set.name.clone(),
                session_rule_set_id.as_deref() == Some(id.as_str()),
                self.listener(OptionsAction::Rules(id)),
            ));
        }

        let mut body =
            div()
                .w_full()
                .flex()
                .flex_col()
                .child(
                    self.render_switch_row(
                        "terminal-highlight-semantic-switch",
                        LucideIcon::Sparkles,
                        self.i18n
                            .t("settings_view.terminal.highlight_rules.semantic_coloring"),
                        semantic_coloring_enabled,
                        None,
                        OptionsAction::Semantic,
                    ),
                )
                .child(self.render_switch_row(
                    "terminal-highlight-context-switch",
                    LucideIcon::Terminal,
                    self.i18n.t("terminal.highlight_override.command_context"),
                    command_context_highlighting_enabled,
                    None,
                    OptionsAction::Context,
                ))
                .child(self.render_switch_row(
                    "terminal-highlight-selection-switch",
                    LucideIcon::Search,
                    self.i18n.t("terminal.highlight_override.selection_matches"),
                    selection_highlighting_enabled,
                    selection_reset,
                    OptionsAction::Selection,
                ))
                .child((self.separator)())
                .child(self.render_section_label(
                    self.i18n.t("settings_view.terminal.highlight_rules.title"),
                ))
                .child(choices.overflow_y_scrollbar())
                .child((self.separator)());

        if self.saved && session_rule_set_id.is_some() {
            body = body.child(
                self.terminal_highlight_action_row(
                    LucideIcon::Save,
                    self.i18n
                        .t("terminal.highlight_override.save_to_connection"),
                    self.listener(OptionsAction::SaveRules),
                ),
            );
        }
        if self.saved && connection_rule_set_id.is_some() {
            body = body.child(self.terminal_highlight_action_row(
                LucideIcon::RotateCcw,
                self.i18n.t("terminal.highlight_override.reset_connection"),
                self.listener(OptionsAction::ResetRules),
            ));
        }
        body = body.child(self.terminal_highlight_action_row(
            LucideIcon::Settings,
            self.i18n.t("terminal.highlight_override.manage_rule_sets"),
            self.listener(OptionsAction::Manage),
        ));

        self.render_subpage_popover(self.i18n.t("terminal.highlight_override.title"), body)
    }

    fn render_terminal_encoding_popover(&self) -> AnyElement {
        let Some(current) = self.encoding else {
            return div().into_any_element();
        };
        let mut choices = div().w_full().flex().flex_col();
        for &encoding in TERMINAL_ENCODINGS {
            choices = choices.child(self.terminal_highlight_choice_row(
                encoding.display_name().to_string(),
                encoding == current,
                self.listener(OptionsAction::Encoding(encoding)),
            ));
        }

        self.render_subpage_popover(
            self.i18n.t("terminal.command_selection.encoding_submenu"),
            choices,
        )
    }

    fn emulation_mode_label(&self, mode: TerminalEmulationMode) -> String {
        self.i18n.t(match mode {
            TerminalEmulationMode::Auto => "ssh.form.emulation_mode_auto",
            TerminalEmulationMode::Xterm => "ssh.form.emulation_mode_xterm",
            TerminalEmulationMode::Vt320 => "ssh.form.emulation_mode_vt320",
            TerminalEmulationMode::Vt220 => "ssh.form.emulation_mode_vt220",
            TerminalEmulationMode::Vt100 => "ssh.form.emulation_mode_vt100",
            TerminalEmulationMode::Vt52 => "ssh.form.emulation_mode_vt52",
        })
    }

    fn render_terminal_emulation_popover(&self) -> AnyElement {
        let Some(current_mode) = self.emulation else {
            return div().into_any_element();
        };

        let mut emulation_choices = div().w_full().flex().flex_col();
        for &mode in TERMINAL_EMULATION_MODES {
            emulation_choices = emulation_choices.child(self.terminal_highlight_choice_row(
                self.emulation_mode_label(mode),
                mode == current_mode,
                self.listener(OptionsAction::Emulation(mode)),
            ));
        }

        let mut body = div()
            .w_full()
            .flex()
            .flex_col()
            .child(
                self.render_section_label(self.i18n.t("terminal.view_menu.emulation_live_section")),
            )
            .child(emulation_choices);

        if let Some(active_term) = self.term_type.as_deref() {
            const POPOVER_TERM_PRESETS: &[&str] = &[
                "xterm-256color",
                "xterm-direct",
                "xterm",
                "tmux-256color",
                "vt420",
                "vt320",
                "vt220",
                "vt102",
                "vt100",
                "vt52",
                "linux",
                "ansi",
                "oxideterm",
            ];
            let mut term_list = div()
                .id("terminal-options-term-scroll")
                .w_full()
                .max_h(px(TERMINAL_OPTIONS_LIST_MAX_HEIGHT))
                .flex()
                .flex_col();
            for &preset in POPOVER_TERM_PRESETS {
                term_list = term_list.child(self.terminal_highlight_choice_row(
                    preset.to_string(),
                    active_term == preset,
                    self.listener(OptionsAction::TermType(Some(preset.to_string()))),
                ));
            }
            body =
                body.child((self.separator)())
                    .child(self.render_section_label(
                        self.i18n.t("terminal.view_menu.term_reconnect_section"),
                    ))
                    .child(term_list.overflow_y_scrollbar());
            if self.term_type_pending_reconnect && self.can_reconnect_with_term {
                body = body
                    .child((self.separator)())
                    .child(self.terminal_highlight_action_row(
                        LucideIcon::RefreshCw,
                        self.i18n.t("terminal.view_menu.term_reconnect_apply"),
                        self.listener(OptionsAction::ReconnectWithTerm),
                    ));
            }
        }

        self.render_subpage_popover(self.i18n.t("terminal.view_menu.emulation_submenu"), body)
    }

    fn terminal_highlight_choice_row(
        &self,
        label: String,
        selected: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        let theme = self.tokens.ui;
        div()
            .h(px(32.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(8.0))
            .rounded(px(self.tokens.radii.md))
            .cursor_pointer()
            .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
            .child(if selected {
                Self::render_lucide_icon(LucideIcon::Check, 13.0, rgb(theme.accent))
            } else {
                div().size(px(13.0)).into_any_element()
            })
            .child(div().flex_1().truncate().child(label))
            .on_mouse_down(MouseButton::Left, listener)
    }

    fn terminal_highlight_action_row(
        &self,
        icon: LucideIcon,
        label: String,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        let theme = self.tokens.ui;
        div()
            .h(px(32.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .px(px(8.0))
            .rounded(px(self.tokens.radii.md))
            .cursor_pointer()
            .text_color(rgb(theme.text))
            .hover(|row| row.bg(rgba((theme.bg_hover << 8) | 0xb3)))
            .child(Self::render_lucide_icon(icon, 13.0, rgb(theme.text_muted)))
            .child(label)
            .on_mouse_down(MouseButton::Left, listener)
    }
}
