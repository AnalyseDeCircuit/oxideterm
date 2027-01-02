use super::*;
use oxideterm_editor_syntax::LanguageId;
use oxideterm_gpui_editor::EditorLanguagePlugins;

const BUILTIN_SENDER_SYNTAX_LANGUAGES: &[LanguageId] = &[
    LanguageId::Bash,
    LanguageId::Zsh,
    LanguageId::Fish,
    LanguageId::Powershell,
    LanguageId::Python,
    LanguageId::Sql,
    LanguageId::Json,
    LanguageId::Yaml,
    LanguageId::Toml,
    LanguageId::Lua,
    LanguageId::Dockerfile,
    LanguageId::Make,
    LanguageId::CMake,
    LanguageId::Diff,
    LanguageId::Markdown,
];

impl ExpandedView {
    pub(super) fn render_terminal_command_sender_controls(
        &self,
        snapshot: &TerminalCommandSenderDocumentSnapshot,
        targets: &[(PaneId, String)],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sender_id = snapshot.id;
        let interval_step = match snapshot.pacing {
            TerminalSenderPacing::Line => TERMINAL_SENDER_INTERVAL_STEP_LINE_MS,
            TerminalSenderPacing::Character => TERMINAL_SENDER_INTERVAL_STEP_CHARACTER_MS,
        };
        let status_label = self.terminal_command_sender_status_label(snapshot);
        let progress_percent = if snapshot.total_units == 0 {
            0.0
        } else {
            (snapshot.completed_units as f32 / snapshot.total_units as f32) * 100.0
        };
        let running = snapshot.status == TerminalCommandSenderStatus::Running;
        let selected_target_count = targets
            .iter()
            .filter(|(id, _)| snapshot.selected_targets.contains(id))
            .count();
        let current_target_label = self.frame.current.clone();
        let status_color = match snapshot.status {
            TerminalCommandSenderStatus::Completed => self.frame.tokens.ui.success,
            TerminalCommandSenderStatus::Failed => self.frame.tokens.ui.error,
            TerminalCommandSenderStatus::Running => self.frame.tokens.ui.accent,
            TerminalCommandSenderStatus::Stopped => self.frame.tokens.ui.warning,
            TerminalCommandSenderStatus::Idle => self.frame.tokens.ui.text_muted,
        };
        let format_controls = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(10.0))
            .flex_wrap()
            .child(self.render_terminal_sender_mode_control(snapshot, cx))
            .child(self.render_terminal_sender_pacing_control(snapshot, cx))
            .child(self.render_terminal_sender_stepper(
                self.i18n.t("terminal.sender.interval"),
                format!("{} ms", snapshot.interval_ms),
                54.0,
                move |this, cx| {
                    this.terminal_command_sender.update(cx, |sender, cx| {
                        sender.adjust_interval(sender_id, -interval_step, cx);
                    });
                },
                move |this, cx| {
                    this.terminal_command_sender.update(cx, |sender, cx| {
                        sender.adjust_interval(sender_id, interval_step, cx);
                    });
                },
                cx,
            ))
            .child(self.render_terminal_sender_stepper(
                self.i18n.t("terminal.sender.repeat"),
                format!("{}×", snapshot.repeat_count),
                36.0,
                move |this, cx| {
                    this.terminal_command_sender.update(cx, |sender, cx| {
                        sender.adjust_repeat_count(sender_id, -1, cx);
                    });
                },
                move |this, cx| {
                    this.terminal_command_sender.update(cx, |sender, cx| {
                        sender.adjust_repeat_count(sender_id, 1, cx);
                    });
                },
                cx,
            ))
            .when(
                !cfg!(target_family = "wasm")
                    && snapshot.input_mode == TerminalSenderInputMode::Text,
                |row| row.child(self.render_terminal_sender_syntax_control(snapshot, window, cx)),
            );

        let target_context = (snapshot.target_scope == TerminalCommandSenderTargetScope::Current)
            .then(|| {
                div()
                    .flex_none()
                    .max_w(px(TERMINAL_SENDER_TARGET_CONTEXT_MAX_WIDTH))
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.frame.tokens.ui.text_muted))
                    .child(Self::render_lucide_icon(
                        LucideIcon::Terminal,
                        12.0,
                        rgb(self.frame.tokens.ui.text_muted),
                    ))
                    .child(div().truncate().child(current_target_label))
                    .into_any_element()
            });
        let selected_targets = (snapshot.target_scope
            == TerminalCommandSenderTargetScope::Selected)
            .then(|| self.render_terminal_sender_target_list(snapshot, targets, cx));
        let selected_group = (snapshot.target_scope == TerminalCommandSenderTargetScope::Group)
            .then(|| self.render_terminal_sender_group_list(snapshot, cx));
        let target_controls = div()
            .w_full()
            .flex()
            .items_center()
            .gap(px(8.0))
            .flex_wrap()
            .child(
                div()
                    .flex_none()
                    .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(self.frame.tokens.ui.text_muted))
                    .child(self.i18n.t("terminal.sender.targets")),
            )
            .child(self.render_terminal_sender_scope_control(snapshot, selected_target_count, cx))
            .when_some(target_context, |row, context| row.child(context))
            .when_some(selected_targets, |row, target_list| {
                row.child(
                    div()
                        .min_w(px(TERMINAL_SENDER_TARGET_LIST_MIN_WIDTH))
                        .flex_1()
                        .child(target_list),
                )
            })
            .when_some(selected_group, |row, group_list| {
                row.child(div().min_w(px(160.0)).flex_1().child(group_list))
            })
            .when(
                !matches!(
                    snapshot.target_scope,
                    TerminalCommandSenderTargetScope::Selected
                        | TerminalCommandSenderTargetScope::Group
                ),
                |row| row.child(div().flex_1().min_w(px(8.0))),
            )
            .when(
                snapshot.status != TerminalCommandSenderStatus::Idle,
                |row| {
                    row.child(
                        div()
                            .flex_none()
                            .text_size(px(11.0))
                            .text_color(rgb(status_color))
                            .child(status_label),
                    )
                    .child(
                        monospace_datum(
                            &self.frame.tokens,
                            format!(
                                "{}/{} · {} {} · {} {}",
                                snapshot.completed_units,
                                snapshot.total_units,
                                self.i18n.t("terminal.sender.accepted"),
                                snapshot.accepted_writes,
                                self.i18n.t("terminal.sender.skipped"),
                                snapshot.skipped_writes
                            ),
                            Some(self.frame.mono_font.clone()),
                            MonospaceDatumOptions::new(MonospaceDatumTone::Muted).text_size(10.0),
                        )
                        .whitespace_nowrap(),
                    )
                },
            )
            .child(self.terminal_sender_run_button(sender_id, running, cx));

        div()
            .flex_none()
            .border_t_1()
            .border_color(self.frame.divider)
            .when(!self.frame.has_background, |controls| {
                controls.bg(rgb(self.frame.tokens.ui.bg))
            })
            .when(snapshot.total_units > 0, |panel| {
                panel.child(
                    div()
                        .h(px(TERMINAL_SENDER_PROGRESS_HEIGHT))
                        .w_full()
                        .bg(self.frame.divider)
                        .child(
                            div()
                                .h_full()
                                .w(relative((progress_percent / 100.0).clamp(0.0, 1.0)))
                                .bg(rgb(self.frame.tokens.ui.accent)),
                        ),
                )
            })
            .child(
                div()
                    .min_h(px(36.0))
                    .px(px(TERMINAL_SENDER_PANEL_PADDING))
                    .py(px(5.0))
                    .flex()
                    .items_center()
                    .child(format_controls),
            )
            .child(
                div()
                    .min_h(px(36.0))
                    .px(px(TERMINAL_SENDER_PANEL_PADDING))
                    .py(px(5.0))
                    .border_t_1()
                    .border_color(self.frame.divider)
                    .flex()
                    .items_center()
                    .child(target_controls),
            )
            .into_any_element()
    }

    fn render_terminal_sender_segmented_group(
        &self,
        control_id: &'static str,
        sender_id: TerminalCommandSenderId,
        active_index: usize,
        labels: &[String],
        items: Vec<AnyElement>,
    ) -> AnyElement {
        let theme = self.frame.tokens.ui;
        let modern = self.frame.tokens.is_modern_shell();
        let item_count = items.len().max(1);
        let active_index = active_index.min(item_count - 1);
        let previous_index = self
            .segmented_motion
            .previous_index_for(control_id, active_index)
            .unwrap_or(active_index)
            .min(item_count - 1);
        let animate = self
            .segmented_motion
            .is_active_for(control_id, active_index)
            && previous_index != active_index;
        let item_width = 1.0 / item_count as f32;
        let active_left = active_index as f32 * item_width;
        let previous_left = previous_index as f32 * item_width;
        let outer_radius = if modern {
            self.frame.tokens.radii.md
        } else {
            self.frame.tokens.radii.sm
        };
        let inner_radius = if modern {
            oxideterm_theme::UiRadii::modern_concentric(outer_radius, 2.0)
        } else {
            (outer_radius - 1.0).max(2.0)
        };
        let active_bg = if modern {
            if theme.is_light() {
                rgb(theme.bg_card)
            } else {
                rgba(0xffffff16)
            }
        } else {
            rgba((theme.accent << 8) | 0x1e)
        };
        let widest_cell = labels
            .iter()
            .map(|label| {
                (oxideterm_gpui_ui::estimate_text_width(
                    label,
                    self.frame.tokens.metrics.ui_text_xs,
                ) + 20.0)
                    .ceil()
            })
            .fold(44.0_f32, f32::max);
        // Reserve equal-width cells so the spring-gliding selection pill aligns
        // cleanly with every localized label without clipping.
        let group_width = (widest_cell * item_count as f32 + 6.0).ceil();
        let indicator = div()
            .absolute()
            .top_0()
            .bottom_0()
            .w(relative(item_width))
            .rounded(px(inner_radius))
            .bg(active_bg)
            .when(modern, |pill| {
                pill.shadow(oxideterm_gpui_ui::modern_pill_shadow(&self.frame.tokens))
            });
        let indicator = oxideterm_gpui_ui::segmented_control::selection_indicator(
            &self.frame.tokens,
            (control_id, sender_id.0),
            indicator,
            previous_left,
            active_left,
            animate,
        );
        div()
            .flex_none()
            .w(px(group_width))
            .max_w_full()
            .h(px(TERMINAL_SENDER_CONTROL_HEIGHT))
            .p(px(2.0))
            .rounded(px(outer_radius))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::hairline_divider_color(
                    &self.frame.tokens,
                    self.frame.has_background,
                )
            } else {
                self.frame.divider
            })
            .bg(if modern {
                oxideterm_gpui_ui::control_soft_fill_color(&self.frame.tokens)
            } else {
                rgba((theme.bg_sunken << 8) | 0xa6)
            })
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(indicator)
                    .children(items),
            )
            .into_any_element()
    }

    fn terminal_sender_segment_item(&self, label: String, active: bool) -> gpui::Div {
        let theme = self.frame.tokens.ui;
        let modern = self.frame.tokens.is_modern_shell();
        let hover_bg = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&self.frame.tokens)
        } else {
            rgb(theme.bg_hover)
        };
        div()
            .relative()
            .flex_1()
            .min_w(px(0.0))
            .h_full()
            .px(px(8.0))
            .rounded(px(if modern {
                oxideterm_theme::UiRadii::modern_concentric(self.frame.tokens.radii.md, 2.0)
            } else {
                (self.frame.tokens.radii.sm - 1.0).max(2.0)
            }))
            .flex()
            .items_center()
            .justify_center()
            .whitespace_nowrap()
            .text_size(px(self.frame.tokens.metrics.ui_text_xs))
            .font_weight(if active {
                gpui::FontWeight::MEDIUM
            } else {
                gpui::FontWeight::NORMAL
            })
            .bg(rgba(0x00000000))
            .text_color(if active {
                rgb(if modern {
                    theme.text_heading
                } else {
                    theme.accent
                })
            } else {
                rgb(theme.text_muted)
            })
            .cursor_pointer()
            .when(!active, |item| {
                item.hover(move |style| style.bg(hover_bg).text_color(rgb(theme.text)))
            })
            .child(label)
    }

    fn render_terminal_sender_mode_control(
        &self,
        snapshot: &TerminalCommandSenderDocumentSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const CONTROL_ID: &str = "terminal-sender-mode";
        let sender_id = snapshot.id;
        let modes = [TerminalSenderInputMode::Text, TerminalSenderInputMode::Hex];
        let active_index = modes
            .iter()
            .position(|mode| *mode == snapshot.input_mode)
            .unwrap_or(0);
        let labels: Vec<String> = modes
            .iter()
            .map(|mode| {
                self.i18n.t(match mode {
                    TerminalSenderInputMode::Text => "terminal.sender.text",
                    TerminalSenderInputMode::Hex => "terminal.sender.hex",
                })
            })
            .collect();
        let items = modes
            .into_iter()
            .enumerate()
            .map(|(index, mode)| {
                let active = index == active_index;
                self.terminal_sender_segment_item(labels[index].clone(), active)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.begin_segmented_motion(CONTROL_ID, active_index, index, cx);
                            this.terminal_command_sender.update(cx, |sender, cx| {
                                sender.set_input_mode(sender_id, mode, cx);
                            });
                            if mode != TerminalSenderInputMode::Text && this.syntax_menu_open {
                                this.syntax_menu_open = false;
                                cx.notify();
                            }
                            cx.stop_propagation();
                        }),
                    )
                    .into_any_element()
            })
            .collect();
        self.render_terminal_sender_segmented_group(
            CONTROL_ID,
            sender_id,
            active_index,
            &labels,
            items,
        )
    }

    fn render_terminal_sender_pacing_control(
        &self,
        snapshot: &TerminalCommandSenderDocumentSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const CONTROL_ID: &str = "terminal-sender-pacing";
        let sender_id = snapshot.id;
        let pacings = [TerminalSenderPacing::Line, TerminalSenderPacing::Character];
        let active_index = pacings
            .iter()
            .position(|pacing| *pacing == snapshot.pacing)
            .unwrap_or(0);
        let labels: Vec<String> = pacings
            .iter()
            .map(|pacing| {
                self.i18n.t(match pacing {
                    TerminalSenderPacing::Line => "terminal.sender.by_line",
                    TerminalSenderPacing::Character
                        if snapshot.input_mode == TerminalSenderInputMode::Hex =>
                    {
                        "terminal.sender.by_byte"
                    }
                    TerminalSenderPacing::Character => "terminal.sender.by_character",
                })
            })
            .collect();
        let items = pacings
            .into_iter()
            .enumerate()
            .map(|(index, pacing)| {
                let active = index == active_index;
                self.terminal_sender_segment_item(labels[index].clone(), active)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.begin_segmented_motion(CONTROL_ID, active_index, index, cx);
                            this.terminal_command_sender.update(cx, |sender, cx| {
                                sender.set_pacing(sender_id, pacing, cx);
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .into_any_element()
            })
            .collect();
        self.render_terminal_sender_segmented_group(
            CONTROL_ID,
            sender_id,
            active_index,
            &labels,
            items,
        )
    }

    fn render_terminal_sender_scope_control(
        &self,
        snapshot: &TerminalCommandSenderDocumentSnapshot,
        selected_target_count: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        const CONTROL_ID: &str = "terminal-sender-scope";
        let sender_id = snapshot.id;
        let scopes = [
            TerminalCommandSenderTargetScope::Current,
            TerminalCommandSenderTargetScope::All,
            TerminalCommandSenderTargetScope::Selected,
            TerminalCommandSenderTargetScope::Group,
        ];
        let active_index = scopes
            .iter()
            .position(|scope| *scope == snapshot.target_scope)
            .unwrap_or(0);
        let labels: Vec<String> = scopes
            .iter()
            .map(|scope| match scope {
                TerminalCommandSenderTargetScope::Current => self.i18n.t("terminal.sender.current"),
                TerminalCommandSenderTargetScope::All => self.i18n.t("terminal.sender.all"),
                TerminalCommandSenderTargetScope::Selected => format!(
                    "{} ({selected_target_count})",
                    self.i18n.t("terminal.sender.selected")
                ),
                TerminalCommandSenderTargetScope::Group => format!(
                    "{} ({selected_target_count})",
                    self.i18n.t("terminal.sender.group")
                ),
            })
            .collect();
        let items = scopes
            .into_iter()
            .enumerate()
            .map(|(index, scope)| {
                let active = index == active_index;
                self.terminal_sender_segment_item(labels[index].clone(), active)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, _window, cx| {
                            this.begin_segmented_motion(CONTROL_ID, active_index, index, cx);
                            this.terminal_command_sender.update(cx, |sender, cx| {
                                sender.set_target_scope(sender_id, scope, cx);
                            });
                            cx.stop_propagation();
                        }),
                    )
                    .into_any_element()
            })
            .collect();
        self.render_terminal_sender_segmented_group(
            CONTROL_ID,
            sender_id,
            active_index,
            &labels,
            items,
        )
    }

    fn render_terminal_sender_target_list(
        &self,
        snapshot: &TerminalCommandSenderDocumentSnapshot,
        targets: &[(PaneId, String)],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sender_id = snapshot.id;
        let mut target_row = div().flex_none().flex().items_center().gap(px(4.0));
        for (id, label) in targets {
            let pane_id = *id;
            let selected = snapshot.selected_targets.contains(&pane_id);
            let options = ActionChipOptions::new()
                .active(selected)
                .height(24.0)
                .radius(ButtonRadius::Sm)
                .idle_text_tone(ActionChipTextTone::Muted);
            target_row = target_row.child(
                action_chip(
                    &self.frame.tokens,
                    label.clone(),
                    Some(Self::render_lucide_icon(
                        if selected {
                            LucideIcon::CheckSquare
                        } else {
                            LucideIcon::Square
                        },
                        12.0,
                        action_chip_foreground(&self.frame.tokens, options),
                    )),
                    options,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        this.terminal_command_sender.update(cx, |sender, cx| {
                            sender.toggle_selected_target(sender_id, pane_id, cx);
                        });
                        cx.stop_propagation();
                    }),
                ),
            );
        }
        // The inner row retains content-sized target chips while the outer
        // viewport owns horizontal overflow at narrow terminal widths.
        div()
            .w_full()
            .overflow_x_scrollbar()
            .child(target_row)
            .into_any_element()
    }

    fn render_terminal_sender_group_list(
        &self,
        snapshot: &TerminalCommandSenderDocumentSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sender_id = snapshot.id;
        let groups = &self.frame.groups;
        if groups.is_empty() {
            return div()
                .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                .text_color(rgb(self.frame.tokens.ui.text_muted))
                .child(self.i18n.t("terminal.sender.no_groups"))
                .into_any_element();
        }

        let mut group_row = div().flex_none().flex().items_center().gap(px(4.0));
        for group in groups {
            let group_id = group.0;
            let selected = snapshot.selected_group_id == Some(group_id);
            let options = ActionChipOptions::new()
                .active(selected)
                .height(24.0)
                .radius(ButtonRadius::Sm)
                .idle_text_tone(ActionChipTextTone::Muted);
            group_row = group_row.child(
                action_chip(
                    &self.frame.tokens,
                    group.1.clone(),
                    Some(Self::render_lucide_icon(
                        if selected {
                            LucideIcon::CheckSquare
                        } else {
                            LucideIcon::Square
                        },
                        12.0,
                        action_chip_foreground(&self.frame.tokens, options),
                    )),
                    options,
                )
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _event, _window, cx| {
                        (this.dispatch)(SenderAction::Group(sender_id, group_id), _window, cx);
                        cx.stop_propagation();
                    }),
                ),
            );
        }
        div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .child(div().overflow_x_scrollbar().child(group_row))
            .child(
                div()
                    .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                    .text_color(rgb(self.frame.tokens.ui.text_muted))
                    .child(self.i18n.t("terminal.sender.group_hint")),
            )
            .into_any_element()
    }

    fn render_terminal_sender_syntax_control(
        &self,
        snapshot: &TerminalCommandSenderDocumentSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let sender_id = snapshot.id;
        let tokens = self.frame.tokens;
        let theme = tokens.ui;
        let modern = tokens.is_modern_shell();
        let divider = if modern {
            oxideterm_gpui_ui::hairline_divider_color(&tokens, self.frame.has_background)
        } else {
            self.frame.divider
        };
        let hover_bg = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&tokens)
        } else {
            rgb(theme.bg_hover)
        };
        let plain_label = self.i18n.t("terminal.session_log.mode_plain");
        let current_label = snapshot
            .syntax_language
            .as_ref()
            .map(|language| EditorLanguagePlugins::language_display_name(language, cx))
            .unwrap_or_else(|| plain_label.clone());
        let was_open = self.syntax_menu_open;
        let trigger = div()
            .id("terminal-sender-syntax-trigger")
            .debug_selector(|| "terminal-sender-syntax-trigger".into())
            .h(px(TERMINAL_SENDER_CONTROL_HEIGHT))
            .px(px(8.0))
            .rounded(px(if modern {
                tokens.radii.md
            } else {
                tokens.radii.sm
            }))
            .border_1()
            .border_color(if was_open {
                rgb(theme.accent)
            } else if modern {
                oxideterm_gpui_ui::control_border_color(&tokens)
            } else {
                divider
            })
            .bg(if modern {
                oxideterm_gpui_ui::control_field_fill_color(&tokens)
            } else {
                rgba((theme.bg_sunken << 8) | 0xa6)
            })
            .flex()
            .items_center()
            .gap(px(5.0))
            .cursor_pointer()
            .hover(move |style| style.bg(hover_bg))
            .track_focus(&self.syntax_menu_focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if this.syntax_menu_open && event.keystroke.key == "escape" {
                    this.syntax_menu_open = false;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    if !was_open {
                        this.syntax_menu_open = true;
                        window.focus(&this.syntax_menu_focus, cx);
                        cx.notify();
                    }
                    cx.stop_propagation();
                }),
            )
            .child(Self::render_lucide_icon(
                LucideIcon::Code,
                12.0,
                rgb(if snapshot.syntax_language.is_some() {
                    theme.accent
                } else {
                    theme.text_muted
                }),
            ))
            .child(
                div()
                    .max_w(px(110.0))
                    .truncate()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text))
                    .child(current_label),
            )
            .child(Self::render_lucide_icon(
                LucideIcon::ChevronDown,
                11.0,
                rgb(theme.text_muted),
            ));

        let popup = was_open.then(|| {
            let max_height = (f32::from(window.viewport_size().height) - 16.0).min(240.0);
            let mut options: Vec<(Option<LanguageId>, String)> =
                Vec::with_capacity(1 + BUILTIN_SENDER_SYNTAX_LANGUAGES.len());
            options.push((None, plain_label));
            for language in BUILTIN_SENDER_SYNTAX_LANGUAGES {
                options.push((Some(language.clone()), language.display_name().to_string()));
            }
            for (language, label) in EditorLanguagePlugins::available_plugin_languages(cx) {
                if !options
                    .iter()
                    .any(|(existing, _)| existing.as_ref() == Some(&language))
                {
                    options.push((Some(language), label));
                }
            }

            let mut menu = oxideterm_gpui_ui::select::select_overlay_popup_with_max_height(
                &tokens, 168.0, max_height,
            )
            .id("terminal-sender-syntax-menu")
            .debug_selector(|| "terminal-sender-syntax-menu".into())
            .occlude()
            .track_focus(&self.syntax_menu_focus)
            .track_scroll(&self.syntax_menu_scroll)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                if this.syntax_menu_open && event.keystroke.key == "escape" {
                    this.syntax_menu_open = false;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.syntax_menu_open = false;
                cx.notify();
            }));

            for (index, (language, label)) in options.into_iter().enumerate() {
                let selected = snapshot.syntax_language == language;
                let choice = language;
                menu = menu.child(
                    oxideterm_gpui_ui::select::select_option(&tokens, label, selected)
                        .id(("terminal-sender-syntax-option", index))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                this.syntax_menu_open = false;
                                this.terminal_command_sender.update(cx, |sender, cx| {
                                    sender.set_syntax_language(sender_id, choice.clone(), cx);
                                });
                                (this.dispatch)(SenderAction::FocusEditor(sender_id), window, cx);
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        ),
                );
            }

            div()
                .absolute()
                .left_0()
                .bottom(px(TERMINAL_SENDER_CONTROL_HEIGHT + 4.0))
                .child(
                    deferred(
                        anchored()
                            .anchor(Corner::BottomLeft)
                            .snap_to_window_with_margin(px(8.0))
                            .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                                &tokens,
                                "terminal-sender-syntax-menu-enter",
                                div().child(menu),
                                4.0,
                                point(0.0, 1.0),
                            )),
                    )
                    .with_priority(oxideterm_gpui_ui::modal::TAURI_SELECT_LAYER_PRIORITY),
                )
        });

        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(self.i18n.t("terminal.highlight_override.title")),
            )
            .child(div().relative().flex_none().child(trigger).children(popup))
            .into_any_element()
    }

    fn render_terminal_sender_stepper(
        &self,
        label: String,
        value: String,
        min_value_width: f32,
        decrement: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        increment: impl Fn(&mut Self, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.frame.tokens.ui;
        let modern = self.frame.tokens.is_modern_shell();
        let divider = if modern {
            oxideterm_gpui_ui::hairline_divider_color(&self.frame.tokens, self.frame.has_background)
        } else {
            self.frame.divider
        };
        let hover_bg = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&self.frame.tokens)
        } else {
            rgb(theme.bg_hover)
        };
        let outer_radius = if modern {
            self.frame.tokens.radii.md
        } else {
            self.frame.tokens.radii.sm
        };
        // Round the end caps concentrically instead of relying on `.clip_rounded()`:
        // the expanded dock already nests inside the Modern sheet + dock clip layers,
        // which hits GPUI's `MAX_FILTER_DEPTH` (2) and skips a third rounded clip pass.
        let inner_radius = if modern {
            oxideterm_theme::UiRadii::modern_concentric(outer_radius, 1.0)
        } else {
            (outer_radius - 1.0).max(0.0)
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(label),
            )
            .child(
                div()
                    .h(px(TERMINAL_SENDER_CONTROL_HEIGHT))
                    .rounded(px(outer_radius))
                    .border_1()
                    .border_color(if modern {
                        oxideterm_gpui_ui::control_border_color(&self.frame.tokens)
                    } else {
                        divider
                    })
                    .bg(if modern {
                        oxideterm_gpui_ui::control_field_fill_color(&self.frame.tokens)
                    } else {
                        rgba((theme.bg_sunken << 8) | 0xa6)
                    })
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .h_full()
                            .w(px(22.0))
                            .rounded_l(px(inner_radius))
                            .border_r_1()
                            .border_color(divider)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_secondary))
                            .cursor_pointer()
                            .hover(move |button| button.bg(hover_bg))
                            .child("−")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _event, _window, cx| {
                                    decrement(this, cx);
                                    cx.stop_propagation();
                                }),
                            ),
                    )
                    .child(
                        div()
                            .h_full()
                            .min_w(px(min_value_width))
                            .px(px(6.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                            .font_family(self.frame.mono_font.clone())
                            .text_color(rgb(theme.text))
                            .child(value),
                    )
                    .child(
                        div()
                            .h_full()
                            .w(px(22.0))
                            .rounded_r(px(inner_radius))
                            .border_l_1()
                            .border_color(divider)
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(self.frame.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_secondary))
                            .cursor_pointer()
                            .hover(move |button| button.bg(hover_bg))
                            .child("+")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _event, _window, cx| {
                                    increment(this, cx);
                                    cx.stop_propagation();
                                }),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn terminal_sender_run_button(
        &self,
        sender_id: TerminalCommandSenderId,
        running: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.frame.tokens.ui;
        let modern = self.frame.tokens.is_modern_shell();
        let label = if running {
            self.i18n.t("terminal.sender.stop")
        } else {
            self.i18n.t("terminal.sender.start")
        };
        let tone_hex = if running { theme.error } else { theme.accent };
        let mut options = oxideterm_gpui_ui::button::ToolbarButtonOptions::compact_text_min_width(
            if modern {
                if running {
                    oxideterm_gpui_ui::button::ButtonVariant::Destructive
                } else {
                    oxideterm_gpui_ui::button::ButtonVariant::Default
                }
            } else {
                oxideterm_gpui_ui::button::ButtonVariant::Outline
            },
            if modern {
                oxideterm_gpui_ui::button::ButtonRadius::Md
            } else {
                oxideterm_gpui_ui::button::ButtonRadius::Sm
            },
            TERMINAL_SENDER_CONTROL_HEIGHT,
            64.0,
            12.0,
            self.frame.tokens.metrics.ui_text_xs,
        );
        if !modern {
            options.background = Some(rgba((tone_hex << 8) | 0x1a));
            options.border = Some(rgba((tone_hex << 8) | 0x66));
            options.text_color = Some(rgb(tone_hex));
            options.hover_background = Some(rgba((tone_hex << 8) | 0x28));
            options.hover_border = Some(rgb(tone_hex));
            options.hover_text_color = Some(rgb(tone_hex));
        }
        oxideterm_gpui_ui::button::toolbar_button(&self.frame.tokens, label, None, options)
            .debug_selector(|| "sender-run-action".to_owned())
            .font_weight(gpui::FontWeight::MEDIUM)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, _window, cx| {
                    if running {
                        this.terminal_command_sender.update(cx, |sender, cx| {
                            sender.stop(sender_id, cx);
                        });
                    } else {
                        (this.dispatch)(SenderAction::Start(sender_id), _window, cx);
                    }
                    cx.stop_propagation();
                }),
            )
            .into_any_element()
    }

    fn terminal_command_sender_status_label(
        &self,
        snapshot: &TerminalCommandSenderDocumentSnapshot,
    ) -> String {
        if let Some(failure) = snapshot.failure {
            return self.i18n.t(match failure {
                TerminalCommandSenderFailure::EmptyInput => "terminal.sender.error_empty",
                TerminalCommandSenderFailure::InvalidHex => "terminal.sender.error_hex",
                TerminalCommandSenderFailure::NoTargets => "terminal.sender.error_targets",
                TerminalCommandSenderFailure::TargetBusy => "terminal.sender.error_busy",
            });
        }
        self.i18n.t(match snapshot.status {
            TerminalCommandSenderStatus::Idle => "terminal.sender.idle",
            TerminalCommandSenderStatus::Running => "terminal.sender.running",
            TerminalCommandSenderStatus::Completed => "terminal.sender.completed",
            TerminalCommandSenderStatus::Stopped => "terminal.sender.stopped",
            TerminalCommandSenderStatus::Failed => "terminal.sender.failed",
        })
    }
}
