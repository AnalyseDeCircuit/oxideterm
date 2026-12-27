use super::*;
use crate::workspace::ime::WorkspaceImeTarget;
use oxideterm_gpui_ui::button::{
    ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, IconButtonOptions, ToolbarButtonOptions,
};
use oxideterm_gpui_ui::text_input::text_caret;
use oxideterm_terminal_recording::{format_cast_time, format_recording_elapsed};

impl WorkspaceApp {
    fn terminal_cast_player_button(
        &self,
        icon: LucideIcon,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        // Cast playback controls are Tauri icon Buttons. Keep their translucent
        // player chrome local, while routing activation through the shared
        // browser-style action guard.
        self.workspace_icon_action_button(
            icon,
            15.0,
            rgb(self.tokens.ui.text),
            IconButtonOptions {
                background: Some(rgba((self.tokens.ui.bg_panel << 8) | 0xcc)),
                border: Some(rgb(self.tokens.ui.border)),
                hover_background: Some(rgb(self.tokens.ui.bg_hover)),
                ..IconButtonOptions::opaque_toolbar(30.0, ButtonRadius::Md)
            },
            listener,
            cx,
        )
    }

    fn terminal_cast_speed_button(
        &self,
        label: &'static str,
        active: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::Div {
        let background = if active {
            rgba((self.tokens.ui.accent << 8) | 0x1f)
        } else {
            rgba((self.tokens.ui.bg_panel << 8) | 0xcc)
        };
        // Playback speed chips borrow outline-button geometry but use cast-player
        // active colors from Tauri, so only the color contract stays feature-local.
        self.workspace_toolbar_action_button(
            label.to_string(),
            None,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: false,
                },
                height: Some(30.0),
                padding_x: Some(10.0),
                font_size: Some(12.0),
                background: Some(background),
                border: Some(if active {
                    rgb(self.tokens.ui.accent)
                } else {
                    rgb(self.tokens.ui.border)
                }),
                text_color: Some(if active {
                    rgb(self.tokens.ui.accent)
                } else {
                    rgb(self.tokens.ui.text_muted)
                }),
                hover_background: Some(background),
                ..ToolbarButtonOptions::default()
            },
            listener,
        )
    }

    fn terminal_cast_text_button(
        &self,
        label: &'static str,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::Div {
        self.workspace_toolbar_action_button(
            label.to_string(),
            None,
            ToolbarButtonOptions {
                button: ButtonOptions {
                    variant: ButtonVariant::Outline,
                    size: ButtonSize::Sm,
                    radius: ButtonRadius::Md,
                    disabled: false,
                },
                height: Some(30.0),
                padding_x: Some(10.0),
                font_size: Some(12.0),
                background: Some(rgba((self.tokens.ui.bg_panel << 8) | 0xcc)),
                border: Some(rgb(self.tokens.ui.border)),
                text_color: Some(rgb(self.tokens.ui.text_muted)),
                hover_background: Some(rgb(self.tokens.ui.bg_hover)),
                ..ToolbarButtonOptions::default()
            },
            listener,
        )
    }

    pub(in crate::workspace) fn render_terminal_recording_controls(
        &self,
        status: TerminalRecordingStatus,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let is_paused = status.state == TerminalRecordingState::Paused;
        let interrupted = self
            .active_pane(cx)
            .is_some_and(|pane| pane.read(cx).recording_interrupted());
        // Clear the top-right terminal search bar when both are open at once.
        let top_offset = if self.search_visible(cx) { 64.0 } else { 12.0 };
        let modern = self.tokens.is_modern_shell();
        let pill_radius = if modern {
            self.tokens.radii.modern_toast_pill()
        } else {
            self.tokens.radii.lg
        };
        div()
            .absolute()
            .top(px(top_offset))
            .right(px(12.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .rounded(px(pill_radius))
            .when(modern, |el| el.clip_rounded())
            .border_1()
            .border_color(rgba((theme.error << 8) | 0x59))
            .bg(rgba((theme.bg_elevated << 8) | 0xe6))
            .px(px(10.0))
            .py(px(6.0))
            .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(
                &self.tokens,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .font_family(settings_mono_font_family(self.settings_store.settings()))
                    .text_color(rgb(theme.error))
                    .child(Self::render_lucide_icon(
                        LucideIcon::Circle,
                        9.0,
                        if is_paused {
                            rgb(theme.text_muted)
                        } else {
                            rgb(theme.error)
                        },
                    ))
                    .child(if interrupted {
                        self.i18n.t("terminal.recording.interrupted")
                    } else if is_paused {
                        self.i18n.t("terminal.recording.paused")
                    } else {
                        self.i18n.t("terminal.recording.recording")
                    })
                    .child(format_recording_elapsed(status.elapsed)),
            )
            .child(self.terminal_cast_player_button(
                if is_paused {
                    LucideIcon::Play
                } else {
                    LucideIcon::Pause
                },
                move |this, _event, _window, cx| {
                    if is_paused {
                        this.resume_active_terminal_recording(cx);
                    } else {
                        this.pause_active_terminal_recording(cx);
                    }
                    cx.stop_propagation();
                },
                cx,
            ))
            .child(self.terminal_cast_player_button(
                LucideIcon::Square,
                |this, _event, _window, cx| {
                    this.stop_active_terminal_recording(cx);
                    cx.stop_propagation();
                },
                cx,
            ))
            .child(self.terminal_cast_player_button(
                LucideIcon::Trash2,
                |this, _event, _window, cx| {
                    this.discard_active_terminal_recording(cx);
                    cx.stop_propagation();
                },
                cx,
            ))
            .into_any_element()
    }

    pub(in crate::workspace) fn render_terminal_cast_player(
        &self,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let search_target = WorkspaceImeTarget::TerminalCastSearch;
        let search_marked = self.marked_text_for_target(search_target, cx);
        let player = self.terminal.read(cx).cast_render_snapshot()?;
        const PLAYER_PANEL_ALPHA: u32 = 0xf2;
        const PLAYER_BORDER_ALPHA: u32 = 0x99;
        let theme = self.tokens.ui;
        let position = player.position;
        let duration = player.duration;
        let progress = if duration <= 0.0 {
            0.0
        } else {
            (position / duration).clamp(0.0, 1.0) as f32
        };
        let search_empty = player.search_query.is_empty() && search_marked.is_none();
        let search_text = if search_empty {
            self.i18n.t("terminal.recording.search_placeholder")
        } else {
            player.search_query.clone()
        };
        let search_results = player.search_results;
        let search_result_count = search_results.len();
        let search_results_empty = search_results.is_empty();
        let pane = player.pane;
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .flex()
                .flex_col()
                .bg(rgba((theme.bg_sunken << 8) | PLAYER_PANEL_ALPHA))
                .child(
                    div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .bg(rgba((theme.bg_sunken << 8) | PLAYER_PANEL_ALPHA))
                        .child(
                            div()
                                .h(px(48.0))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap(px(12.0))
                                .px(px(16.0))
                                .border_b_1()
                                .border_color(rgba((theme.border << 8) | PLAYER_BORDER_ALPHA))
                                .child(
                                    div()
                                        .min_w(px(0.0))
                                        .flex_1()
                                        .flex()
                                        .items_center()
                                        .gap(px(12.0))
                                        .child(
                                            div()
                                                .max_w(px(400.0))
                                                .truncate()
                                                .text_size(px(14.0))
                                                .text_color(rgb(theme.text))
                                                .child(if player.read_failed {
                                                    self.i18n.t("terminal.recording.read_failed")
                                                } else {
                                                    player.file_name
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex_none()
                                                .text_size(px(11.0))
                                                .font_family(settings_mono_font_family(
                                                    self.settings_store.settings(),
                                                ))
                                                .text_color(rgb(theme.text_muted))
                                                .child(format!(
                                                    "{}x{}",
                                                    player.width, player.height
                                                )),
                                        ),
                                )
                                .child(
                                    div()
                                        .size(px(28.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(self.tokens.radii.sm))
                                        .cursor_pointer()
                                        .bg(if player.search_visible {
                                            rgb(theme.bg_hover)
                                        } else {
                                            rgba(0x00000000)
                                        })
                                        .hover(move |style| style.bg(rgb(theme.bg_hover)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _event, window, cx| {
                                                this.terminal.update(cx, |terminal, cx| {
                                                    terminal.toggle_cast_search(cx);
                                                });
                                                this.ime_marked_text = None;
                                                window.focus(&this.focus_handle, cx);
                                                cx.stop_propagation();
                                                cx.notify();
                                            }),
                                        )
                                        .child(Self::render_lucide_icon(
                                            LucideIcon::Search,
                                            16.0,
                                            if player.search_visible {
                                                rgb(theme.text)
                                            } else {
                                                rgb(theme.text_muted)
                                            },
                                        )),
                                )
                                .child(
                                    div()
                                        .text_size(px(11.0))
                                        .text_color(rgb(theme.text_muted))
                                        .when(!player.search_query.is_empty(), |label| {
                                            label.child(format!(
                                                "{} {}",
                                                search_result_count,
                                                self.i18n.t("terminal.recording.matches")
                                            ))
                                        }),
                                )
                                .child(
                                    div()
                                        .size(px(28.0))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(self.tokens.radii.sm))
                                        .cursor_pointer()
                                        .hover(move |style| style.bg(rgb(theme.bg_hover)))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _event, _window, cx| {
                                                this.close_terminal_cast_player(cx);
                                                cx.stop_propagation();
                                            }),
                                        )
                                        .child(Self::render_lucide_icon(
                                            LucideIcon::X,
                                            16.0,
                                            rgb(theme.text_muted),
                                        )),
                                ),
                        )
                        .when(player.search_visible, |player_view| {
                            player_view.child(
                                div()
                                    .flex_none()
                                    .border_b_1()
                                    .border_color(rgba((theme.border << 8) | PLAYER_BORDER_ALPHA))
                                    .bg(rgba((theme.bg_panel << 8) | 0x99))
                                    .px(px(16.0))
                                    .py(px(8.0))
                                    .child(
                                        div()
                                            .max_w(px(512.0))
                                            .flex()
                                            .items_center()
                                            .gap(px(8.0))
                                            .child(Self::render_lucide_icon(
                                                LucideIcon::Search,
                                                14.0,
                                                rgb(theme.text_muted),
                                            ))
                                            .child(
                                                self.text_input_with_workspace_ime(
                                                    search_target,
                                                    div()
                                                        .h(px(30.0))
                                                        .flex_1()
                                                        .min_w(px(0.0))
                                                        .flex()
                                                        .items_center()
                                                        .rounded(px(self.tokens.radii.md))
                                                        .border_1()
                                                        .border_color(if player.search_focused {
                                                            rgba((theme.accent << 8) | 0x80)
                                                        } else {
                                                            rgba((theme.border << 8) | 0x80)
                                                        })
                                                        .bg(rgba((theme.bg_hover << 8) | 0x99))
                                                        .px(px(8.0))
                                                        .text_size(px(13.0))
                                                        .text_color(if search_empty {
                                                            rgb(theme.text_muted)
                                                        } else {
                                                            rgb(theme.text)
                                                        })
                                                        .child(
                                                            div()
                                                                .flex()
                                                                .items_center()
                                                                .overflow_hidden()
                                                                .child(search_text)
                                                                .when_some(
                                                                    search_marked,
                                                                    |input, marked| {
                                                                        input.child(
                                                                            div()
                                                                                .underline()
                                                                                .text_color(rgb(
                                                                                    theme.text,
                                                                                ))
                                                                                .child(
                                                                                    marked
                                                                                        .to_string(
                                                                                        ),
                                                                                ),
                                                                        )
                                                                    },
                                                                )
                                                                .when(
                                                                    player.search_focused,
                                                                    |input| {
                                                                        input.child(text_caret(
                                                                            &self.tokens,
                                                                            self.input_caret
                                                                                .visible(),
                                                                        ))
                                                                    },
                                                                ),
                                                        ),
                                                    |this, cx| {
                                                        this.terminal.update(
                                                            cx,
                                                            |terminal, _cx| {
                                                                terminal.focus_cast_search();
                                                            },
                                                        );
                                                    },
                                                    cx,
                                                ),
                                            )
                                            .when(!player.search_query.is_empty(), |row| {
                                                row.child(
                                                    div()
                                                        .flex_none()
                                                        .text_size(px(12.0))
                                                        .text_color(rgb(theme.text_muted))
                                                        .child(format!(
                                                            "{} {}",
                                                            search_result_count,
                                                            self.i18n
                                                                .t("terminal.recording.matches")
                                                        )),
                                                )
                                            }),
                                    ),
                            )
                        })
                        .when(!player.search_query.is_empty(), |player_view| {
                            player_view.child(
                                div()
                                    .flex_none()
                                    .max_h(px(118.0))
                                    .overflow_hidden()
                                    .border_b_1()
                                    .border_color(rgba((theme.border << 8) | PLAYER_BORDER_ALPHA))
                                    .bg(rgba((theme.bg_panel << 8) | 0x99))
                                    .px(px(16.0))
                                    .py(px(8.0))
                                    .when(search_results_empty, |panel| {
                                        panel.child(
                                            div()
                                                .text_size(px(12.0))
                                                .text_color(rgb(theme.text_muted))
                                                .child(
                                                    self.i18n
                                                        .t("terminal.recording.search_no_results"),
                                                ),
                                        )
                                    })
                                    .when(!search_results_empty, |panel| {
                                        panel.child(div().flex().flex_col().gap(px(2.0)).children(
                                            search_results.iter().map(|result| {
                                                let at = result.at;
                                                let snippet = result.snippet.clone();
                                                div()
                                                    .h(px(22.0))
                                                    .flex()
                                                    .items_center()
                                                    .gap(px(8.0))
                                                    .rounded(px(self.tokens.radii.sm))
                                                    .px(px(6.0))
                                                    .cursor_pointer()
                                                    .hover(move |style| {
                                                        style.bg(rgb(theme.bg_hover))
                                                    })
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(
                                                            move |this, _event, _window, cx| {
                                                                this.terminal.update(
                                                                    cx,
                                                                    |owner, cx| {
                                                                        owner.seek_cast_time(at, cx)
                                                                    },
                                                                );
                                                                cx.stop_propagation();
                                                            },
                                                        ),
                                                    )
                                                    .child(
                                                        div()
                                                            .w(px(48.0))
                                                            .text_size(px(11.0))
                                                            .font_family(settings_mono_font_family(
                                                                self.settings_store.settings(),
                                                            ))
                                                            .text_color(rgb(theme.text_muted))
                                                            .child(format_cast_time(at)),
                                                    )
                                                    .child(Self::render_lucide_icon(
                                                        LucideIcon::ChevronRight,
                                                        12.0,
                                                        rgb(theme.text_muted),
                                                    ))
                                                    .child(
                                                        div()
                                                            .flex_1()
                                                            .min_w(px(0.0))
                                                            .truncate()
                                                            .text_size(px(11.0))
                                                            .font_family(settings_mono_font_family(
                                                                self.settings_store.settings(),
                                                            ))
                                                            .text_color(rgb(theme.text_muted))
                                                            .child(snippet),
                                                    )
                                            }),
                                        ))
                                    }),
                            )
                        })
                        .child(div().flex_1().min_h(px(0.0)).child(
                            pane.map(|pane| pane.into_any_element()).unwrap_or_else(|| {
                                div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_color(rgb(theme.text_muted))
                                    .child(self.i18n.t("terminal.recording.player_empty"))
                                    .into_any_element()
                            }),
                        ))
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .flex_col()
                                .gap(px(10.0))
                                .p(px(14.0))
                                .border_t_1()
                                .border_color(rgba((theme.border << 8) | PLAYER_BORDER_ALPHA))
                                .child(select_anchor_probe(
                                    SelectAnchorId::TerminalCastSeekbar,
                                    div()
                                        .h(px(10.0))
                                        .flex()
                                        .items_center()
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(
                                                |this, event: &MouseDownEvent, _window, cx| {
                                                    this.terminal.update(cx, |terminal, _cx| {
                                                        terminal.begin_cast_seek_drag();
                                                    });
                                                    this.apply_terminal_cast_seek_from_x(
                                                        f32::from(event.position.x),
                                                        cx,
                                                    );
                                                    cx.stop_propagation();
                                                },
                                            ),
                                        )
                                        .child(
                                            div()
                                                .h(px(6.0))
                                                .w_full()
                                                .rounded_full()
                                                .overflow_hidden()
                                                .bg(rgba((theme.bg_panel << 8) | 0xcc))
                                                .child(
                                                    div()
                                                        .h_full()
                                                        .w(relative(progress))
                                                        .rounded_full()
                                                        .bg(rgb(theme.accent)),
                                                ),
                                        ),
                                    {
                                        let workspace = cx.entity();
                                        move |anchor, _window, cx| {
                                            let _ = workspace.update(cx, |this, _cx| {
                                                this.select_anchors.insert(anchor.id, anchor);
                                            });
                                        }
                                    },
                                ))
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap(px(10.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(self.terminal_cast_player_button(
                                                    if player.playing {
                                                        LucideIcon::Pause
                                                    } else {
                                                        LucideIcon::Play
                                                    },
                                                    |this, _event, _window, cx| {
                                                        this.toggle_terminal_cast_playback(cx);
                                                        cx.stop_propagation();
                                                    },
                                                    cx,
                                                ))
                                                .child(self.terminal_cast_speed_button(
                                                    "0.5x",
                                                    player.speed == 0.5,
                                                    cx.listener(|this, _event, _window, cx| {
                                                        this.set_terminal_cast_speed(0.5, cx);
                                                        cx.stop_propagation();
                                                    }),
                                                ))
                                                .child(self.terminal_cast_speed_button(
                                                    "1x",
                                                    player.speed == 1.0,
                                                    cx.listener(|this, _event, _window, cx| {
                                                        this.set_terminal_cast_speed(1.0, cx);
                                                        cx.stop_propagation();
                                                    }),
                                                ))
                                                .child(self.terminal_cast_speed_button(
                                                    "2x",
                                                    player.speed == 2.0,
                                                    cx.listener(|this, _event, _window, cx| {
                                                        this.set_terminal_cast_speed(2.0, cx);
                                                        cx.stop_propagation();
                                                    }),
                                                )),
                                        )
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap(px(8.0))
                                                .child(self.terminal_cast_text_button(
                                                    "-10s",
                                                    cx.listener(|this, _event, _window, cx| {
                                                        this.seek_terminal_cast_by_seconds(
                                                            -10.0, cx,
                                                        );
                                                        cx.stop_propagation();
                                                    }),
                                                ))
                                                .child(self.terminal_cast_text_button(
                                                    "+10s",
                                                    cx.listener(|this, _event, _window, cx| {
                                                        this.seek_terminal_cast_by_seconds(
                                                            10.0, cx,
                                                        );
                                                        cx.stop_propagation();
                                                    }),
                                                )),
                                        ),
                                ),
                        ),
                )
                .into_any_element(),
        )
    }
}
