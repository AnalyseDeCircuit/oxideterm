use super::*;

impl QuickCommandsView {
    pub(crate) fn render_quick_command_body(
        &self,
        snapshot: &QuickCommandsRenderSnapshot,
        contexts: &[QuickCommandTargetContext],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = div()
            .w_full()
            .flex_1()
            .h_full()
            .min_w(px(0.0))
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col();
        if let Some(execution) = snapshot.pending_execution.as_ref() {
            // Execution confirmation owns the full drawer height without the browse search bar.
            return body
                .when(snapshot.managing, |body| {
                    body.child(self.render_quick_command_toolbar(snapshot, cx))
                })
                .child(self.render_quick_command_execution(execution, snapshot, contexts, cx))
                .into_any_element();
        }

        let body = if snapshot.managing {
            body.child(self.render_quick_command_toolbar(snapshot, cx))
        } else {
            body.child(self.render_quick_command_launcher_header(snapshot, cx))
        };

        body.when_some(snapshot.category_editor.as_ref(), |body, _| {
            body.child(self.render_quick_command_category_editor(snapshot, cx))
        })
        .when_some(snapshot.command_editor.as_ref(), |body, _| {
            body.child(self.render_quick_command_editor(snapshot, cx))
        })
        .child(self.render_quick_command_rows(snapshot, cx))
        .into_any_element()
    }

    pub(super) fn render_quick_command_launcher_header(
        &self,
        snapshot: &QuickCommandsRenderSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let active_category = snapshot
            .data
            .categories
            .iter()
            .find(|category| category.id == snapshot.active_category);
        let active_name = active_category
            .map(|category| category.name.as_str())
            .unwrap_or("System");
        let active_count = snapshot
            .category_counts
            .get(snapshot.active_category.as_str())
            .copied()
            .unwrap_or_default();
        let trigger_label = format!("{active_name} ({active_count})");
        let labels = snapshot
            .data
            .categories
            .iter()
            .map(|category| {
                let count = snapshot
                    .category_counts
                    .get(category.id.as_str())
                    .copied()
                    .unwrap_or_default();
                format!("{} ({count})", category.name)
            })
            .collect::<Vec<_>>();
        let trigger_width = oxideterm_gpui_ui::select::estimate_select_trigger_width(
            &self.tokens,
            116.0,
            210.0,
            labels.iter().map(String::as_str),
        );
        let anchor_slot = self.category_menu_anchor.clone();
        let category_trigger = div()
            .flex_none()
            .child(
                oxideterm_gpui_ui::select::select_trigger(
                    &self.tokens,
                    trigger_label,
                    false,
                    false,
                )
                .id("quick-commands-launcher-category")
                .w(px(trigger_width))
                .h(px(if modern { 28.0 } else { 26.0 }))
                .when(modern, |trigger| {
                    trigger.rounded(px(self.tokens.radii.modern_row()))
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        this.category_menu_open = !this.category_menu_open;
                        cx.stop_propagation();
                        cx.notify();
                    }),
                ),
            )
            .on_children_prepainted(move |bounds, _, _| {
                if let Some(first) = bounds.first().copied() {
                    anchor_slot.set(Some(first));
                }
            });

        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(if modern { 8.0 } else { 6.0 }))
            .border_b_1()
            .border_color(if modern {
                oxideterm_gpui_ui::hairline_divider_color(&self.tokens, self.has_background)
            } else {
                rgba((theme.border << 8) | 0x80)
            })
            .px(px(10.0))
            .py(px(if modern { 6.0 } else { 4.0 }))
            .child(category_trigger)
            .child(div().flex_1().min_w(px(0.0)).child(
                self.render_quick_command_compact_search_input(
                    snapshot.query.clone(),
                    snapshot.focused_input,
                    self.i18n.t("terminal.quick_commands.search_placeholder"),
                    cx,
                ),
            ))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(self.quick_command_tooltip_icon_button(
                        LucideIcon::Settings,
                        "quick-commands-launcher-manage",
                        self.i18n.t("terminal.quick_commands.manage"),
                        |this, _event, window, cx| {
                            this.category_menu_open = false;
                            this.dispatch(QuickCommandsRequest::OpenManager, Some(window), cx);
                            cx.stop_propagation();
                        },
                        cx,
                    ))
                    .child(self.quick_command_pin_button(
                        snapshot.pinned,
                        |this, _event, _window, cx| {
                            this.state
                                .update(cx, |terminal, _cx| terminal.toggle_pinned());
                            cx.stop_propagation();
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.quick_command_icon_button(
                        LucideIcon::X,
                        |this, _event, window, cx| {
                            this.close_terminal_quick_commands_panel(cx);
                            this.dispatch(QuickCommandsRequest::FocusPane, Some(window), cx);
                            cx.stop_propagation();
                            cx.notify();
                        },
                        cx,
                    )),
            )
            .into_any_element()
    }

    pub(crate) fn render_launcher_category_dropdown(
        &self,
        snapshot: &QuickCommandsRenderSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        use gpui::{AnchoredPositionMode, Corner, anchored, deferred, point};
        use oxideterm_gpui_ui::{
            modal::{TAURI_SELECT_LAYER_PRIORITY, popover_backdrop},
            select::{
                select_option_action, select_option_element, select_overlay_popup_with_max_height,
            },
        };

        let Some(bounds) = self.category_menu_anchor.get() else {
            return div().into_any_element();
        };
        let theme = self.tokens.ui;
        let menu_width = f32::from(bounds.size.width).max(168.0);
        let mut popup = select_overlay_popup_with_max_height(&self.tokens, menu_width, 220.0);
        for category in &snapshot.data.categories {
            let category_id = category.id.clone();
            let selected = category.id == snapshot.active_category;
            let count = snapshot
                .category_counts
                .get(category.id.as_str())
                .copied()
                .unwrap_or_default();
            let icon_color = category
                .icon_color
                .as_deref()
                .and_then(oxideterm_quick_commands::parse_icon_color)
                .unwrap_or(if selected {
                    theme.accent
                } else {
                    theme.text_muted
                });
            let row = div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(8.0))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(Self::render_lucide_icon(
                            quick_command_lucide_icon(category.icon),
                            13.0,
                            rgb(icon_color),
                        ))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .child(category.name.clone()),
                        ),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(count.to_string()),
                );
            let option = select_option_action(
                select_option_element(&self.tokens, row, selected),
                false,
                false,
                cx.listener(move |this, _event, _window, cx| {
                    this.category_menu_open = false;
                    this.state.update(cx, |terminal, _cx| {
                        terminal.select_category(&category_id);
                        terminal.set_focused_input(QuickCommandInput::Search);
                    });
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
            popup = popup.child(option);
        }

        popover_backdrop()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.category_menu_open = false;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _event, _window, cx| {
                    this.category_menu_open = false;
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(
                deferred(
                    anchored()
                        .anchor(Corner::TopLeft)
                        .position(bounds.bottom_left())
                        .offset(point(
                            px(0.0),
                            px(if self.tokens.is_modern_shell() {
                                6.0
                            } else {
                                4.0
                            }),
                        ))
                        .position_mode(AnchoredPositionMode::Window)
                        .snap_to_window_with_margin(px(8.0))
                        .child(overlay_content_boundary(popup)),
                )
                .with_priority(TAURI_SELECT_LAYER_PRIORITY),
            )
            .into_any_element()
    }

    pub(super) fn render_quick_command_toolbar(
        &self,
        snapshot: &QuickCommandsRenderSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let hover_bg = self.quick_command_hover_bg();
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.0))
            .border_b_1()
            .border_color(if modern {
                oxideterm_gpui_ui::hairline_divider_color(&self.tokens, self.has_background)
            } else {
                rgba((theme.border << 8) | 0x99)
            })
            .p(px(if modern { 10.0 } else { 8.0 }))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .child(self.render_quick_command_text_input(
                        QuickCommandInput::Search,
                        snapshot.query.clone(),
                        snapshot.focused_input,
                        self.i18n.t("terminal.quick_commands.search_placeholder"),
                        cx,
                    )),
            )
            .child(
                div()
                    .h(px(32.0))
                    .px(px(if modern { 10.0 } else { 8.0 }))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .rounded(px(if modern {
                        self.tokens.radii.md
                    } else {
                        self.tokens.radii.md
                    }))
                    .border_1()
                    .border_color(if modern {
                        oxideterm_gpui_ui::control_border_color(&self.tokens)
                    } else {
                        rgba((theme.border << 8) | 0x99)
                    })
                    .when(modern, |button| {
                        button
                            .bg(oxideterm_gpui_ui::control_soft_fill_color(&self.tokens))
                            .shadow(oxideterm_gpui_ui::modern_control_shadow(&self.tokens))
                    })
                    .cursor_pointer()
                    .text_color(rgb(if modern { theme.text } else { theme.text_muted }))
                    .hover(move |style| style.bg(hover_bg).text_color(rgb(theme.text)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _event, window, cx| {
                            if this.state.read(cx).manager_open() {
                                this.start_quick_command_create(cx);
                                window.focus(&this.focus, cx);
                            } else {
                                this.dispatch(QuickCommandsRequest::OpenManager, Some(window), cx);
                            }
                            cx.stop_propagation();
                        }),
                    )
                    .child(Self::render_lucide_icon(
                        if snapshot.managing {
                            LucideIcon::Plus
                        } else {
                            LucideIcon::Settings
                        },
                        14.0,
                        rgb(theme.text_muted),
                    ))
                    .child(self.render_display_text_with_role(
                        SelectableTextRole::NonSelectable,
                        "quick-command-add-button",
                        "label",
                        self.i18n.t(if snapshot.managing {
                            "terminal.quick_commands.add"
                        } else {
                            "terminal.quick_commands.manage"
                        }),
                        theme.text_muted,
                        cx,
                    )),
            )
            .into_any_element()
    }

    pub(super) fn render_quick_command_execution(
        &self,
        execution: &QuickCommandExecutionDraft,
        snapshot: &QuickCommandsRenderSnapshot,
        contexts: &[QuickCommandTargetContext],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let contexts = if execution.targets.is_empty() {
            contexts
        } else {
            &execution.targets
        };
        let prepared = oxideterm_quick_commands::prepare_quick_command_draft(
            &execution.command,
            contexts,
            &execution.parameter_values,
        );
        let can_run = prepared
            .as_ref()
            .is_ok_and(|prepared| !prepared.targets.is_empty());
        let mut parameters = div().flex().flex_col().gap(px(8.0));
        for (index, parameter) in execution.command.parameters.iter().enumerate() {
            let empty = Zeroizing::new(String::new());
            let value = execution.parameter_values.get(index).unwrap_or(&empty);
            let input = if parameter.kind == QuickCommandParameterKind::Secret {
                self.render_quick_command_secret_input(
                    QuickCommandInput::ParameterDefault(index),
                    value,
                    snapshot.focused_input,
                    parameter.label.clone(),
                    cx,
                )
            } else {
                self.render_quick_command_text_input(
                    QuickCommandInput::ParameterDefault(index),
                    value.to_string(),
                    snapshot.focused_input,
                    parameter.label.clone(),
                    cx,
                )
            };
            let mut field = div()
                .flex()
                .flex_col()
                .gap(px(4.0))
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(theme.text_muted))
                        .child(parameter.label.clone()),
                )
                .child(input);
            if parameter.kind == QuickCommandParameterKind::Choice {
                let modern = self.tokens.is_modern_shell();
                let mut choices = div()
                    .flex()
                    .items_center()
                    .gap(px(if modern { 6.0 } else { 4.0 }))
                    .flex_wrap();
                for choice in &parameter.choices {
                    let choice_for_click = choice.clone();
                    let selected = choice == value.as_str();
                    choices = choices.child(
                        self.quick_command_text_button(
                            choice.clone(),
                            true,
                            cx.listener(move |this, _event, _window, cx| {
                                this.state.update(cx, |terminal, _cx| {
                                    terminal.set_execution_parameter_value(
                                        index,
                                        choice_for_click.clone(),
                                    )
                                });
                                cx.stop_propagation();
                                cx.notify();
                            }),
                        )
                        .border_color(if selected {
                            if modern {
                                rgba((theme.accent << 8) | 0x70)
                            } else {
                                rgb(theme.accent)
                            }
                        } else if modern {
                            oxideterm_gpui_ui::control_border_color(&self.tokens)
                        } else {
                            rgba((theme.border << 8) | 0x99)
                        })
                        .when(modern && selected, |button| {
                            button
                                .bg(rgba(
                                    (theme.accent << 8)
                                        | if theme.is_light() { 0x16 } else { 0x24 },
                                ))
                                .text_color(rgb(theme.accent))
                                .shadow(oxideterm_gpui_ui::modern_pill_shadow(&self.tokens))
                        }),
                    );
                }
                field = field.child(choices);
            }
            parameters = parameters.child(field);
        }
        let contains_secret_values = execution
            .command
            .parameters
            .iter()
            .zip(&execution.parameter_values)
            .any(|(parameter, value)| {
                parameter.kind == QuickCommandParameterKind::Secret && !value.is_empty()
            });
        let preview = match &prepared {
            Ok(prepared) => {
                let mut rows = div().flex().flex_col().gap(px(6.0));
                for target in &prepared.targets {
                    let risk = target.risk;
                    rows = rows.child(
                        div()
                            .rounded(px(if self.tokens.is_modern_shell() {
                                self.tokens.radii.md
                            } else {
                                self.tokens.radii.md
                            }))
                            .border_1()
                            .border_color(if self.tokens.is_modern_shell() {
                                oxideterm_gpui_ui::hairline_divider_color(
                                    &self.tokens,
                                    self.has_background,
                                )
                            } else {
                                rgba((theme.border << 8) | 0x99)
                            })
                            .when(self.tokens.is_modern_shell(), |card| {
                                card.bg(oxideterm_gpui_ui::control_soft_fill_color(&self.tokens))
                            })
                            .p(px(if self.tokens.is_modern_shell() {
                                9.0
                            } else {
                                7.0
                            }))
                            .flex()
                            .flex_col()
                            .gap(px(3.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .text_size(px(self.tokens.metrics.ui_text_sm))
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .text_color(rgb(theme.text))
                                            .child(target.label.clone()),
                                    )
                                    .when_some(risk, |row, risk| {
                                        row.child(status_pill(
                                            &self.tokens,
                                            quick_command_risk_label(&self.i18n, risk)
                                                .to_uppercase(),
                                            StatusPillOptions::new(quick_command_risk_tone(risk))
                                                .compact(),
                                        ))
                                    }),
                            )
                            .child(
                                div()
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .font_family(self.mono_font.clone())
                                    .text_color(rgb(theme.accent))
                                    .child(if contains_secret_values {
                                        self.i18n
                                            .t("terminal.quick_commands.preview_contains_secrets")
                                    } else {
                                        // GPUI owns one frame-local display copy; the runtime
                                        // source remains zeroizing and is cleared on close.
                                        target.command.to_string()
                                    }),
                            ),
                    );
                }
                if !prepared.unavailable_targets.is_empty() {
                    rows = rows.child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.warning))
                            .child(
                                self.i18n
                                    .t("terminal.quick_commands.unavailable_targets")
                                    .replace(
                                        "{{targets}}",
                                        &prepared.unavailable_targets.join(", "),
                                    ),
                            ),
                    );
                }
                rows.into_any_element()
            }
            Err(errors) => div()
                .rounded(px(self.tokens.radii.md))
                .border_1()
                .border_color(rgba((theme.error << 8) | 0x99))
                .p(px(7.0))
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .text_color(rgb(theme.error))
                .child(
                    errors
                        .iter()
                        .map(|error| quick_command_template_error_label(&self.i18n, error))
                        .collect::<Vec<_>>()
                        .join("; "),
                )
                .into_any_element(),
        };
        let form = div()
            .w_full()
            .flex_none()
            .p(px(12.0))
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(theme.text))
                    .child(
                        self.i18n
                            .t("terminal.quick_commands.execution_title")
                            .replace("{{name}}", &execution.command.name),
                    ),
            )
            .when(!execution.command.parameters.is_empty(), |body| {
                body.child(parameters)
            })
            .child(
                div()
                    .text_size(px(self.tokens.metrics.ui_text_xs))
                    .text_color(rgb(theme.text_muted))
                    .child(self.i18n.t("terminal.quick_commands.preview")),
            )
            .child(preview)
            .into_any_element();
        let footer = div()
            .flex()
            .justify_end()
            .gap(px(8.0))
            .child(self.quick_command_text_button(
                self.i18n.t("terminal.quick_commands.cancel"),
                true,
                cx.listener(|this, _event, _window, cx| {
                    this.cancel_terminal_quick_command_execution(cx);
                    cx.stop_propagation();
                }),
            ))
            .child(self.quick_command_primary_button(
                self.i18n.t(if execution.command.send_enter {
                    "terminal.quick_commands.run"
                } else {
                    "terminal.quick_commands.send_text"
                }),
                can_run,
                cx.listener(|this, _event, window, cx| {
                    this.dispatch(QuickCommandsRequest::ConfirmExecution, Some(window), cx);
                    cx.stop_propagation();
                }),
            ))
            .p(px(12.0))
            .into_any_element();
        let scroll = self.state.read(cx).editor_scroll.clone();
        div()
            .flex_1()
            .min_h_0()
            .overflow_hidden()
            .child(quick_command_editor_frame(
                form,
                footer,
                &scroll,
                &self.tokens,
            ))
            .into_any_element()
    }

    pub(super) fn render_quick_command_rows(
        &self,
        snapshot: &QuickCommandsRenderSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        if snapshot.visible_commands.is_empty() {
            return div()
                .flex_1()
                .min_h(px(96.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.0))
                .text_color(rgb(theme.text_muted))
                .child(Self::render_lucide_icon(
                    LucideIcon::Zap,
                    18.0,
                    rgb(theme.text_muted),
                ))
                .child(self.render_display_text_with_role(
                    SelectableTextRole::PlainDocument,
                    "quick-commands-empty",
                    snapshot.query.as_str(),
                    if snapshot.query.trim().is_empty() {
                        self.i18n.t("terminal.quick_commands.empty_category")
                    } else {
                        self.i18n.t("terminal.quick_commands.empty_search")
                    },
                    theme.text_muted,
                    cx,
                ))
                .into_any_element();
        }

        let state = snapshot.list_state.clone();
        let estimated_height = if snapshot.managing {
            QUICK_COMMAND_LIST_ESTIMATED_HEIGHT
        } else {
            QUICK_COMMAND_LAUNCHER_ESTIMATED_HEIGHT
        };
        let spec = TauriVirtualListSpec::new(px(estimated_height), QUICK_COMMAND_LIST_OVERSCAN);
        let workspace = cx.entity();
        let visible_commands = snapshot.visible_commands.clone();
        let pinned = snapshot.pinned;
        let managing = snapshot.managing;
        let highlighted_command = snapshot.highlighted_command.clone();
        div()
            .w_full()
            .flex_1()
            .min_h(px(0.0))
            .overflow_hidden()
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(tauri_virtual_list(
                state,
                spec,
                move |index, _window, cx| {
                    workspace.update(cx, |this, cx| {
                        this.render_quick_command_list_item(
                            index,
                            &visible_commands,
                            pinned,
                            managing,
                            highlighted_command.as_deref(),
                            cx,
                        )
                    })
                },
            ))
            .into_any_element()
    }

    pub(super) fn render_quick_command_list_item(
        &self,
        index: usize,
        visible_commands: &[CommandRow],
        pinned: bool,
        managing: bool,
        highlighted_command: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let total = visible_commands.len();
        let Some(command) = visible_commands.get(index).cloned() else {
            return div().into_any_element();
        };
        if !managing {
            return div()
                .w_full()
                .px(px(6.0))
                .when(index == 0, |item| item.pt(px(4.0)))
                .pb(px(if index + 1 == total { 4.0 } else { 2.0 }))
                .child(self.render_quick_command_launcher_row(
                    command,
                    pinned,
                    highlighted_command,
                    cx,
                ))
                .into_any_element();
        }
        div()
            .px(px(8.0))
            .when(index == 0, |item| item.pt(px(8.0)))
            .pb(px(if index + 1 == total { 8.0 } else { 4.0 }))
            .child(self.render_quick_command_row(
                command,
                pinned,
                managing,
                highlighted_command,
                cx,
            ))
            .into_any_element()
    }

    fn cross_category_badge(&self, command_category: &str, cx: &App) -> Option<String> {
        let store = &self.state.read(cx).store;
        if command_category == store.active_category {
            return None;
        }
        store
            .categories
            .iter()
            .find(|category| category.id == command_category)
            .map(|category| category.name.clone())
    }

    fn render_quick_command_launcher_row(
        &self,
        command: CommandRow,
        pinned: bool,
        highlighted_command: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let risk = quick_command_risk_badge(&command.command);
        let category_badge = self.cross_category_badge(&command.category, cx);
        let command_for_insert = command.clone();
        let command_for_run = command.clone();
        let command_id_for_hover = command.id.clone();
        let highlighted = highlighted_command == Some(command.id.as_str());
        let selection_group_id = selection_id("quick-command-launcher-row", command.id.as_str());
        let command_alpha: f32 = if highlighted { 0.98 } else { 0.88 };
        let command_alpha_byte = (command_alpha * 255.0).round() as u32;
        let description = command
            .description
            .as_deref()
            .map(str::trim)
            .filter(|desc| !desc.is_empty())
            .map(str::to_owned);
        let modern = self.tokens.is_modern_shell();
        let row_hover_bg = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
        } else {
            rgba((theme.bg_hover << 8) | 0xb3)
        };
        div()
            .w_full()
            .rounded(px(if modern {
                self.tokens.radii.md
            } else {
                self.tokens.radii.sm
            }))
            .px(px(if modern { 10.0 } else { 8.0 }))
            .py(px(if modern { 6.0 } else { 5.0 }))
            .flex()
            .items_center()
            .gap(px(8.0))
            .bg(if highlighted {
                row_hover_bg
            } else {
                rgba(0x00000000)
            })
            .hover(move |style| style.bg(row_hover_bg))
            .on_mouse_move(
                cx.listener(move |this, _event: &gpui::MouseMoveEvent, _window, cx| {
                    if this.state.update(cx, |terminal, _cx| {
                        terminal.set_highlighted_command(command_id_for_hover.clone())
                    }) {
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, window, cx| {
                            this.category_menu_open = false;
                            this.insert_quick_command_into_command_bar(
                                command_for_insert.command.clone(),
                                pinned,
                                window,
                                cx,
                            );
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .min_w(px(0.0))
                                    .truncate()
                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgb(theme.text))
                                    .child(self.render_row_safe_selectable_display_text_in_group(
                                        selection_group_id,
                                        "quick-command-launcher-cell",
                                        ("name", command.id.as_str()),
                                        0,
                                        command.name.clone(),
                                        theme.text,
                                        None,
                                        cx,
                                    )),
                            )
                            .when_some(category_badge, |row, category_name| {
                                row.child(status_pill(
                                    &self.tokens,
                                    category_name,
                                    StatusPillOptions::new(StatusTone::Neutral).compact(),
                                ))
                            })
                            .when(!command.send_enter, |row| {
                                row.child(status_pill(
                                    &self.tokens,
                                    self.i18n.t("terminal.quick_commands.text_only_badge"),
                                    StatusPillOptions::new(StatusTone::Neutral).compact(),
                                ))
                            })
                            .when_some(risk, |row, risk| {
                                row.child(status_pill(
                                    &self.tokens,
                                    quick_command_risk_badge_label(&self.i18n, risk)
                                        .to_uppercase(),
                                    StatusPillOptions::new(quick_command_risk_badge_tone(risk))
                                        .compact()
                                        .strong(),
                                ))
                            })
                            .when_some(
                                (!command.availability.host_patterns.is_empty()).then(|| {
                                    format!(
                                        "{}: {}",
                                        self.i18n.t(match command.availability.match_field {
                                            QuickCommandMatchField::Host => {
                                                "terminal.quick_commands.match_host"
                                            }
                                            QuickCommandMatchField::ConnectionName => {
                                                "terminal.quick_commands.match_connection"
                                            }
                                            QuickCommandMatchField::All => {
                                                "terminal.quick_commands.match_all"
                                            }
                                        }),
                                        command.availability.host_patterns.join(", ")
                                    )
                                }),
                                |row, pattern| {
                                    row.child(
                                        status_pill(
                                            &self.tokens,
                                            pattern,
                                            StatusPillOptions::new(StatusTone::Neutral).compact(),
                                        )
                                        .font_family(self.mono_font.clone()),
                                    )
                                },
                            )
                            .when_some(description, |row, description| {
                                row.child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .truncate()
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .text_color(rgba((theme.text_muted << 8) | 0xb3))
                                        .child(
                                            self.render_row_safe_selectable_display_text_in_group_with_alpha(
                                                selection_group_id,
                                                "quick-command-launcher-cell",
                                                ("description", command.id.as_str()),
                                                1,
                                                description,
                                                theme.text_muted,
                                                0xb3 as f32 / 255.0,
                                                None,
                                                cx,
                                            ),
                                        ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .w_full()
                            .min_w(px(0.0))
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_family(self.mono_font.clone())
                            .text_color(rgba((theme.accent << 8) | command_alpha_byte))
                            .child(
                                self.render_row_safe_selectable_display_text_in_group_with_alpha(
                                    selection_group_id,
                                    "quick-command-launcher-cell",
                                    ("command", command.id.as_str()),
                                    2,
                                    command.command.clone(),
                                    theme.accent,
                                    command_alpha,
                                    Some(self.mono_font.clone()),
                                    cx,
                                ),
                            ),
                    ),
            )
            .child(self.quick_command_launcher_run_button(
                if command.send_enter {
                    LucideIcon::Play
                } else {
                    LucideIcon::Terminal
                },
                highlighted,
                move |this, _event, window, cx| {
                    this.category_menu_open = false;
                    this.dispatch(
                        QuickCommandsRequest::Run((*command_for_run).clone()),
                        Some(window),
                        cx,
                    );
                    cx.stop_propagation();
                },
                cx,
            ))
            .into_any_element()
    }

    pub(super) fn render_quick_command_row(
        &self,
        command: CommandRow,
        pinned: bool,
        managing: bool,
        highlighted_command: Option<&str>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let risk = quick_command_risk_badge(&command.command);
        let category_badge = self.cross_category_badge(&command.category, cx);
        let same_category = category_badge.is_none();
        let command_for_insert = command.clone();
        let command_for_run = command.clone();
        let command_for_primary_action = command.clone();
        let command_id_for_move_up = command.id.clone();
        let command_id_for_move_down = command.id.clone();
        let command_id_for_delete = command.id.clone();
        let command_id_for_hover = command.id.clone();
        let keep_open_for_insert = pinned;
        let highlighted = highlighted_command == Some(command.id.as_str());
        let selection_group_id = selection_id("quick-command-row", command.id.as_str());
        let modern = self.tokens.is_modern_shell();
        let row_hover_bg = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
        } else {
            rgba((theme.bg_hover << 8) | 0xb3)
        };
        div()
            .rounded(px(if modern {
                self.tokens.radii.md
            } else {
                self.tokens.radii.md
            }))
            .px(px(if modern { 10.0 } else { 8.0 }))
            .py(px(if modern { 9.0 } else { 8.0 }))
            .flex()
            .items_center()
            .gap(px(8.0))
            .text_color(rgb(theme.text_muted))
            .bg(if highlighted {
                row_hover_bg
            } else {
                rgba(0x00000000)
            })
            .hover(move |style| {
                style
                    .bg(row_hover_bg)
                    .text_color(rgb(theme.text))
            })
            .on_mouse_move(
                cx.listener(move |this, _event: &gpui::MouseMoveEvent, _window, cx| {
                    // Mouse hover and ArrowUp/ArrowDown share the same active
                    // row state, matching browser menu focus without changing
                    // row-safe selectable click bubbling.
                    if this.state.update(cx, |terminal, _cx| {
                        terminal
                            .set_highlighted_command(command_id_for_hover.clone())
                    }) {
                        cx.notify();
                    }
                }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _event, window, cx| {
                            if managing {
                                this.start_quick_command_edit(
                                    (*command_for_primary_action).clone(),
                                    cx,
                                );
                            } else {
                                this.insert_quick_command_into_command_bar(
                                    command_for_insert.command.clone(),
                                    keep_open_for_insert,
                                    window,
                                    cx,
                                );
                            }
                            if managing {
                                window.focus(&this.focus, cx);
                            }
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text))
                                    .child(self.render_row_safe_selectable_display_text_in_group(
                                        selection_group_id,
                                        "quick-command-row-cell",
                                        ("name", command.id.as_str()),
                                        0,
                                        command.name.clone(),
                                        theme.text,
                                        None,
                                        cx,
                                    )),
                            )
                            .when_some(category_badge, |row, category_name| {
                                row.child(status_pill(
                                    &self.tokens,
                                    category_name,
                                    StatusPillOptions::new(StatusTone::Neutral).compact(),
                                ))
                            })
                            .when(!command.send_enter, |row| {
                                row.child(status_pill(
                                    &self.tokens,
                                    self.i18n.t("terminal.quick_commands.text_only_badge"),
                                    StatusPillOptions::new(StatusTone::Neutral).compact(),
                                ))
                            })
                            .when_some(risk, |row, risk| {
                                row.child(
                                    status_pill(
                                        &self.tokens,
                                        quick_command_risk_badge_label(&self.i18n, risk)
                                            .to_uppercase(),
                                        StatusPillOptions::new(quick_command_risk_badge_tone(risk))
                                            .compact()
                                            .strong(),
                                    ),
                                )
                            })
                            .when_some(
                                (!command.availability.host_patterns.is_empty())
                                    .then(|| format!("{}: {}", self.i18n.t(match command.availability.match_field {
                                        QuickCommandMatchField::Host => "terminal.quick_commands.match_host",
                                        QuickCommandMatchField::ConnectionName => "terminal.quick_commands.match_connection",
                                        QuickCommandMatchField::All => "terminal.quick_commands.match_all",
                                    }), command.availability.host_patterns.join(", "))),
                                |row, pattern| {
                                row.child(
                                    status_pill(
                                        &self.tokens,
                                        pattern,
                                        StatusPillOptions::new(StatusTone::Neutral).compact(),
                                    )
                                    .font_family(self.mono_font.clone()),
                                )
                            }),
                    )
                    .child(
                        div()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .font_family(self.mono_font.clone())
                            .text_color(rgba((theme.accent << 8) | 0xd9))
                            .child(self.render_row_safe_selectable_display_text_in_group_with_alpha(
                                selection_group_id,
                                "quick-command-row-cell",
                                ("command", command.id.as_str()),
                                1,
                                command.command.clone(),
                                theme.accent,
                                0xd9 as f32 / 255.0,
                                Some(self.mono_font.clone()),
                                cx,
                            )),
                    )
                    .when_some(command.description.as_ref(), |row, description| {
                        row.child(
                            div()
                                .truncate()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgba((theme.text_muted << 8) | 0xcc))
                                .child(self.render_row_safe_selectable_display_text_in_group_with_alpha(
                                    selection_group_id,
                                    "quick-command-row-cell",
                                    ("description", command.id.as_str()),
                                    2,
                                    description.clone(),
                                    theme.text_muted,
                                    0xcc as f32 / 255.0,
                                    None,
                                    cx,
                                )),
                        )
                    }),
            )
            .child(self.quick_command_action_button(
                if command.send_enter {
                    LucideIcon::Play
                } else {
                    LucideIcon::Terminal
                },
                move |this, _event, window, cx| {
                    this.dispatch(QuickCommandsRequest::Run((*command_for_run).clone()), Some(window), cx);
                    cx.stop_propagation();
                },
                cx,
            ))
            .when(managing, |row| {
                row.when(same_category, |row| {
                    row.child(self.quick_command_action_button(
                        LucideIcon::ArrowUp,
                        move |this, _event, _window, cx| {
                            this.enqueue(Edit::Move(command_id_for_move_up.clone(), -1), cx);
                            cx.stop_propagation();
                            cx.notify();
                        },
                        cx,
                    ))
                    .child(self.quick_command_action_button(
                        LucideIcon::ArrowDown,
                        move |this, _event, _window, cx| {
                            this.enqueue(Edit::Move(command_id_for_move_down.clone(), 1), cx);
                            cx.stop_propagation();
                            cx.notify();
                        },
                        cx,
                    ))
                })
                .child(self.quick_command_action_button(
                    LucideIcon::Trash2,
                    move |this, _event, _window, cx| {
                        this.enqueue(Edit::Delete(command_id_for_delete.clone()), cx);
                        cx.stop_propagation();
                        cx.notify();
                    },
                    cx,
                ))
            })
            .into_any_element()
    }
}
