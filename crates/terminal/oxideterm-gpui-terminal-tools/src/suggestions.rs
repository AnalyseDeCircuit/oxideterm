// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{StatusPillOptions, StatusTone, icons::LucideIcon, status_pill};
use oxideterm_i18n::I18n;
use oxideterm_terminal::command_completion::{
    TerminalCommandSuggestion, TerminalCommandSuggestionKind,
};
use oxideterm_theme::ThemeTokens;
pub type Click = Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>;
pub enum SuggestionAction<'a> {
    Scope(bool),
    Pause,
    Clear,
    Accept(&'a TerminalCommandSuggestion),
    Remove(&'a str),
}
pub struct SuggestionMenu<'a> {
    pub tokens: ThemeTokens,
    pub i18n: &'a I18n,
    pub mono_font: SharedString,
    pub all: bool,
    pub previous_scope: usize,
    pub transition_active: bool,
    pub paused: bool,
    pub failed: bool,
    pub dispatch: std::rc::Rc<dyn Fn(SuggestionAction<'_>, &mut App)>,
    pub button: &'a dyn Fn(LucideIcon, f32, &'static str, Click) -> AnyElement,
}
use oxideterm_gpui_ui::modal::rounded_shell_child_radius;

fn terminal_command_suggestion_risk_tone(risk: &str) -> StatusTone {
    if risk == "high" {
        StatusTone::Error
    } else {
        StatusTone::Warning
    }
}

impl SuggestionMenu<'_> {
    pub fn render(
        &self,
        suggestions: &[TerminalCommandSuggestion],
        highlighted: Option<usize>,
        show_history: bool,
    ) -> AnyElement {
        const SUGGESTIONS_HEADER_BG_ALPHA: u32 = 0x99;
        const SUGGESTIONS_ROW_HOVER_ALPHA: u32 = 0x99;

        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let border_color = if modern && !theme.is_light() {
            rgba(0xffffff22)
        } else if modern {
            oxideterm_gpui_ui::control_border_color(&self.tokens)
        } else {
            oxideterm_gpui_ui::control_hover_border_color(&self.tokens)
        };
        let mut menu = oxideterm_gpui_ui::material_surface(
            &self.tokens,
            div(),
            oxideterm_gpui_ui::MaterialRole::Popover,
        )
        .absolute()
        .bottom_full()
        .mb(px(if modern { 6.0 } else { 4.0 }))
        .left(px(12.0))
        .w(px(720.0))
        .max_w(relative(0.96))
        .overflow_hidden()
        .rounded(px(if modern {
            self.tokens.radii.lg
        } else {
            self.tokens.radii.lg
        }))
        .when(modern, |menu| menu.clip_rounded())
        .border_1()
        .border_color(border_color)
        .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
            &self.tokens,
        ))
        .occlude()
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .font_family(self.mono_font.clone());

        if show_history {
            let active_scope = usize::from(self.all);
            let control_id = "command-history-scope";
            let previous_scope = self.previous_scope;
            let transition_active = self.transition_active;
            let current_scope_label = self.i18n.t("terminal.history.current");
            let all_scope_label = self.i18n.t("terminal.history.all");
            let scope_width = oxideterm_gpui_ui::estimate_segmented_control_width(
                &self.tokens,
                240.0,
                360.0,
                false,
                [
                    (current_scope_label.as_str(), None),
                    (all_scope_label.as_str(), None),
                ],
            );
            let scope_items = [(false, current_scope_label), (true, all_scope_label)]
                .into_iter()
                .enumerate()
                .map(|(index, (all, label))| {
                    oxideterm_gpui_ui::segmented_control_item(
                        &self.tokens,
                        label,
                        index == active_scope,
                    )
                    .rounded_none()
                    .px(px(8.0))
                    .py(px(4.0))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .on_mouse_down(MouseButton::Left, {
                        let dispatch = self.dispatch.clone();
                        move |_: &MouseDownEvent, _: &mut Window, cx: &mut App| {
                            dispatch(SuggestionAction::Scope(all), cx);
                            cx.stop_propagation();
                        }
                    })
                    .into_any_element()
                })
                .collect::<Vec<_>>();
            let paused = self.paused;
            menu = menu
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .px_2()
                        .py_1()
                        .child(oxideterm_gpui_ui::segmented_control(
                            &self.tokens,
                            control_id,
                            oxideterm_gpui_ui::SegmentedControlOptions::new(
                                active_scope,
                                previous_scope,
                                2,
                            )
                            .user_transition_active(transition_active)
                            .underline(scope_width),
                            scope_items,
                        ))
                        .child((self.button)(
                            if paused {
                                LucideIcon::Play
                            } else {
                                LucideIcon::Pause
                            },
                            14.0,
                            if paused {
                                "terminal.history.resume"
                            } else {
                                "terminal.history.pause"
                            },
                            Box::new({
                                let dispatch = self.dispatch.clone();
                                move |_: &MouseDownEvent, _: &mut Window, cx: &mut App| {
                                    dispatch(SuggestionAction::Pause, cx);
                                    cx.stop_propagation();
                                }
                            }),
                        ))
                        .child((self.button)(
                            LucideIcon::Trash2,
                            14.0,
                            if self.all {
                                "terminal.history.clear_all"
                            } else {
                                "terminal.history.clear_current"
                            },
                            Box::new({
                                let dispatch = self.dispatch.clone();
                                move |_: &MouseDownEvent, _: &mut Window, cx: &mut App| {
                                    dispatch(SuggestionAction::Clear, cx);
                                    cx.stop_propagation();
                                }
                            }),
                        )),
                )
                .when(suggestions.is_empty(), |menu| {
                    menu.child(
                        div()
                            .px_3()
                            .py_2()
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t("terminal.history.empty")),
                    )
                })
                .when(self.failed, |menu| {
                    menu.child(
                        div()
                            .px_3()
                            .py_2()
                            .text_color(rgb(theme.error))
                            .child(self.i18n.t("terminal.history.error")),
                    )
                });
        }

        let mut group_cursor = None;
        for (index, suggestion) in suggestions.iter().enumerate() {
            if group_cursor != Some(suggestion.group_label_key) {
                group_cursor = Some(suggestion.group_label_key);
                menu = menu.child(
                    div()
                        .when(index == 0 && !modern, |header| {
                            header.rounded_t(px(rounded_shell_child_radius(self.tokens.radii.lg)))
                        })
                        .border_b_1()
                        .border_color(oxideterm_gpui_ui::hairline_divider_color(
                            &self.tokens,
                            false,
                        ))
                        .bg(rgba((theme.bg << 8) | SUGGESTIONS_HEADER_BG_ALPHA))
                        .px(px(12.0))
                        .py(px(4.0))
                        .text_size(px(10.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(theme.text_muted))
                        .child(self.i18n.t(suggestion.group_label_key).to_uppercase()),
                );
            }

            let suggestion_for_click = suggestion.clone();
            let active = highlighted == Some(index);
            let is_quick_command = suggestion.kind == TerminalCommandSuggestionKind::QuickCommand;
            menu = menu.child(
                div()
                    .id(("command-history-row", index))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .px(px(12.0))
                    .py(px(8.0))
                    .cursor_pointer()
                    .text_size(px(13.0))
                    .text_color(if active {
                        rgb(theme.text)
                    } else {
                        rgb(theme.text_muted)
                    })
                    .bg(if active {
                        rgb(theme.bg_hover)
                    } else {
                        rgba(0x00000000)
                    })
                    .hover(move |style| {
                        style
                            .bg(rgba((theme.bg_hover << 8) | SUGGESTIONS_ROW_HOVER_ALPHA))
                            .text_color(rgb(theme.text))
                    })
                    .on_mouse_down(MouseButton::Left, {
                        let dispatch = self.dispatch.clone();
                        move |_: &MouseDownEvent, _: &mut Window, cx: &mut App| {
                            dispatch(SuggestionAction::Accept(&suggestion_for_click), cx);
                            cx.stop_propagation();
                        }
                    })
                    .when(is_quick_command, |row| {
                        row.child(
                            gpui::svg()
                                .path("lucide/zap.svg")
                                .size(px(14.0))
                                .flex_none()
                                .text_color(rgb(theme.accent)),
                        )
                    })
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .flex()
                            .flex_col()
                            .child(div().truncate().child(suggestion.label.clone()))
                            .when_some(suggestion.description.clone(), |column, description| {
                                column.child(
                                    div()
                                        .truncate()
                                        .text_size(px(11.0))
                                        .text_color(rgb(theme.text_muted))
                                        .child(description),
                                )
                            }),
                    )
                    .when_some(suggestion.risk, |row, risk| {
                        row.child(status_pill(
                            &self.tokens,
                            risk.to_uppercase(),
                            StatusPillOptions::new(terminal_command_suggestion_risk_tone(risk))
                                .compact()
                                .strong(),
                        ))
                    })
                    .child(status_pill(
                        &self.tokens,
                        self.i18n.t(suggestion.source_label_key),
                        StatusPillOptions::new(if is_quick_command {
                            StatusTone::Accent
                        } else {
                            StatusTone::Neutral
                        })
                        .compact(),
                    ))
                    .when(show_history && !is_quick_command, |row| {
                        let command_to_remove =
                            zeroize::Zeroizing::new(suggestion.insert_text.clone());
                        row.child((self.button)(
                            LucideIcon::X,
                            12.0,
                            "terminal.history.delete",
                            Box::new({
                                let dispatch = self.dispatch.clone();
                                move |_: &MouseDownEvent, _: &mut Window, cx: &mut App| {
                                    dispatch(SuggestionAction::Remove(&command_to_remove), cx);
                                    cx.stop_propagation();
                                }
                            }),
                        ))
                    }),
            );
        }
        menu.into_any_element()
    }
}
