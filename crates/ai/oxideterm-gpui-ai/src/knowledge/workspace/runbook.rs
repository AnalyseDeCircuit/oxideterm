use gpui::{
    AnyElement, ClipboardItem, Context, MouseButton, Task, div, prelude::*, px, rgb, rgba, svg,
};
use oxideterm_gpui_ui::{
    IconButtonOptions, ToolbarButtonOptions,
    button::{ButtonRadius, ButtonVariant},
    color_for_background, icon_button,
    icons::LucideIcon,
    toolbar_button,
};

use super::KnowledgeWorkspaceView;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum KnowledgeRunTarget {
    LocalShell,
    ConnectedSsh {
        node_id: String,
        label: String,
    },
    SavedSsh {
        connection_id: String,
        label: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KnowledgeRunTargetOption {
    pub target: KnowledgeRunTarget,
    pub connected: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KnowledgeRunResult {
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    pub error: Option<String>,
    pub truncated: bool,
}

#[derive(Default)]
pub(super) struct KnowledgeRunbookState {
    pub open: bool,
    pub collapsed: bool,
    pub command: String,
    pub selected_target: Option<KnowledgeRunTarget>,
    pub target_picker_open: bool,
    pub running: bool,
    pub result: Option<KnowledgeRunResult>,
    pub active_task: Option<Task<()>>,
    pub run_generation: u64,
}

impl KnowledgeWorkspaceView {
    pub fn open_runbook_command(&mut self, command: String, cx: &mut Context<Self>) {
        let trimmed = command.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        let targets = (self.bindings.run_targets)(cx);
        let selected = self
            .runbook
            .selected_target
            .as_ref()
            .filter(|current| targets.iter().any(|opt| &opt.target == *current))
            .cloned()
            .or_else(|| {
                targets
                    .iter()
                    .find(|opt| opt.connected)
                    .map(|opt| opt.target.clone())
            })
            .unwrap_or(KnowledgeRunTarget::LocalShell);

        self.runbook.open = true;
        self.runbook.collapsed = false;
        self.runbook.command = trimmed;
        self.runbook.selected_target = Some(selected);
        self.runbook.target_picker_open = false;
        self.runbook.active_task = None;
        self.runbook.running = false;
        self.runbook.result = None;
        cx.notify();
    }

    fn execute_runbook(&mut self, cx: &mut Context<Self>) {
        if self.runbook.command.trim().is_empty() {
            return;
        }
        let target = self
            .runbook
            .selected_target
            .clone()
            .unwrap_or(KnowledgeRunTarget::LocalShell);
        let command = self.runbook.command.clone();
        self.runbook.run_generation = self.runbook.run_generation.wrapping_add(1);
        let generation = self.runbook.run_generation;
        self.runbook.collapsed = false;
        self.runbook.target_picker_open = false;
        self.runbook.running = true;
        self.runbook.result = None;

        let exec_task = (self.bindings.execute_runbook)(target, command, cx);
        self.runbook.active_task = Some(cx.spawn(async move |this, cx| {
            let result = exec_task.await;
            let _ = this.update(cx, |view, cx| {
                if view.runbook.run_generation != generation {
                    return;
                }
                view.runbook.running = false;
                view.runbook.active_task = None;
                view.runbook.result = Some(result);
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn stop_runbook(&mut self, cx: &mut Context<Self>) {
        self.runbook.run_generation = self.runbook.run_generation.wrapping_add(1);
        self.runbook.active_task = None;
        self.runbook.running = false;
        cx.notify();
    }

    fn close_runbook(&mut self, cx: &mut Context<Self>) {
        self.runbook.run_generation = self.runbook.run_generation.wrapping_add(1);
        self.runbook.active_task = None;
        self.runbook.running = false;
        self.runbook.open = false;
        self.runbook.target_picker_open = false;
        cx.notify();
    }

    fn target_display_label(&self, target: &KnowledgeRunTarget) -> String {
        match target {
            KnowledgeRunTarget::LocalShell => self.i18n.t("ai.knowledge.runbook.local_shell"),
            KnowledgeRunTarget::ConnectedSsh { label, .. }
            | KnowledgeRunTarget::SavedSsh { label, .. } => label.clone(),
        }
    }

    pub(super) fn render_runbook_drawer(&self, cx: &Context<Self>) -> Option<AnyElement> {
        if !self.runbook.open {
            return None;
        }
        let selected = self
            .runbook
            .selected_target
            .clone()
            .unwrap_or(KnowledgeRunTarget::LocalShell);
        let selected_label = self.target_display_label(&selected);
        let selected_connected = matches!(selected, KnowledgeRunTarget::ConnectedSsh { .. });
        let command_preview: String = self
            .runbook
            .command
            .lines()
            .next()
            .unwrap_or_default()
            .trim()
            .to_string();
        let extra_lines = self.runbook.command.lines().count().saturating_sub(1);
        let command_label = if extra_lines > 0 {
            format!("{command_preview} (+{extra_lines})")
        } else {
            command_preview
        };

        let header = div()
            .w_full()
            .h(px(34.0))
            .px(px(10.0))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .border_b_1()
            .border_color(if self.runbook.collapsed {
                rgba(0x00000000)
            } else {
                rgb(self.tokens.ui.border)
            })
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(
                        div()
                            .id("knowledge-runbook-target-trigger")
                            .h(px(24.0))
                            .px(px(8.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .rounded(px(if self.tokens.is_modern_shell() {
                                self.tokens.radii.modern_capsule(24.0)
                            } else {
                                self.tokens.radii.sm
                            }))
                            .border_1()
                            .border_color(if self.tokens.is_modern_shell() {
                                oxideterm_gpui_ui::control_border_color(&self.tokens)
                            } else {
                                rgb(self.tokens.ui.border)
                            })
                            .bg(if self.tokens.is_modern_shell() {
                                oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
                            } else {
                                rgb(self.tokens.ui.bg)
                            })
                            .hover(|style| {
                                style.bg(if self.tokens.is_modern_shell() {
                                    oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
                                } else {
                                    rgb(self.tokens.ui.bg_hover)
                                })
                            })
                            .cursor_pointer()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.runbook.target_picker_open =
                                        !this.runbook.target_picker_open;
                                    cx.notify();
                                    cx.stop_propagation();
                                }),
                            )
                            .when(selected_connected, |pill| {
                                pill.child(
                                    div()
                                        .size(px(6.0))
                                        .rounded_full()
                                        .bg(rgb(self.tokens.ui.success)),
                                )
                            })
                            .child(
                                div()
                                    .max_w(px(180.0))
                                    .truncate()
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .text_color(rgb(self.tokens.ui.text))
                                    .child(selected_label),
                            )
                            .child(
                                svg()
                                    .path(LucideIcon::ChevronDown.path())
                                    .size(px(12.0))
                                    .text_color(rgb(self.tokens.ui.text_muted)),
                            ),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(self.tokens.ui.text_secondary))
                            .child(command_label),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(if self.runbook.running {
                        toolbar_button(
                            &self.tokens,
                            self.i18n.t("ai.knowledge.runbook.stop"),
                            Some(Self::render_lucide_icon(
                                LucideIcon::Square,
                                12.0,
                                rgb(self.tokens.ui.text),
                            )),
                            ToolbarButtonOptions::compact_text(
                                ButtonVariant::Outline,
                                ButtonRadius::Sm,
                                24.0,
                                8.0,
                                self.tokens.metrics.ui_text_xs,
                            ),
                        )
                        .id("knowledge-runbook-stop")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.stop_runbook(cx);
                                cx.stop_propagation();
                            }),
                        )
                        .into_any_element()
                    } else {
                        toolbar_button(
                            &self.tokens,
                            self.i18n.t("ai.knowledge.runbook.run"),
                            Some(Self::render_lucide_icon(
                                LucideIcon::Play,
                                12.0,
                                rgb(self.tokens.ui.bg),
                            )),
                            ToolbarButtonOptions::compact_text(
                                ButtonVariant::Default,
                                ButtonRadius::Sm,
                                24.0,
                                8.0,
                                self.tokens.metrics.ui_text_xs,
                            ),
                        )
                        .id("knowledge-runbook-execute")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.execute_runbook(cx);
                                cx.stop_propagation();
                            }),
                        )
                        .into_any_element()
                    })
                    .child(
                        toolbar_button(
                            &self.tokens,
                            self.i18n.t("ai.knowledge.runbook.open_terminal"),
                            Some(Self::render_lucide_icon(
                                LucideIcon::Terminal,
                                12.0,
                                rgb(self.tokens.ui.text),
                            )),
                            ToolbarButtonOptions::compact_text(
                                ButtonVariant::Outline,
                                ButtonRadius::Sm,
                                24.0,
                                8.0,
                                self.tokens.metrics.ui_text_xs,
                            ),
                        )
                        .id("knowledge-runbook-open-terminal")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                let target = this
                                    .runbook
                                    .selected_target
                                    .clone()
                                    .unwrap_or(KnowledgeRunTarget::LocalShell);
                                let command = this.runbook.command.clone();
                                (this.bindings.open_runbook_in_terminal)(
                                    target, command, window, cx,
                                );
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .when(self.runbook.result.is_some(), |actions| {
                        actions.child(
                            icon_button(
                                &self.tokens,
                                Self::render_lucide_icon(
                                    LucideIcon::Copy,
                                    13.0,
                                    rgb(self.tokens.ui.text_muted),
                                ),
                                IconButtonOptions::compact(24.0),
                            )
                            .id("knowledge-runbook-copy")
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    if let Some(result) = &this.runbook.result {
                                        let mut combined = String::new();
                                        if !result.stdout.is_empty() {
                                            combined.push_str(&result.stdout);
                                        }
                                        if !result.stderr.is_empty() {
                                            if !combined.is_empty() && !combined.ends_with('\n') {
                                                combined.push('\n');
                                            }
                                            combined.push_str(&result.stderr);
                                        }
                                        if let Some(err) = &result.error {
                                            if !combined.is_empty() && !combined.ends_with('\n') {
                                                combined.push('\n');
                                            }
                                            combined.push_str(err);
                                        }
                                        cx.write_to_clipboard(ClipboardItem::new_string(combined));
                                    }
                                    cx.stop_propagation();
                                }),
                            ),
                        )
                    })
                    .child(
                        icon_button(
                            &self.tokens,
                            Self::render_lucide_icon(
                                if self.runbook.collapsed {
                                    LucideIcon::ChevronRight
                                } else {
                                    LucideIcon::ChevronDown
                                },
                                13.0,
                                rgb(self.tokens.ui.text_muted),
                            ),
                            IconButtonOptions::compact(24.0),
                        )
                        .id("knowledge-runbook-collapse")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.runbook.collapsed = !this.runbook.collapsed;
                                this.runbook.target_picker_open = false;
                                cx.notify();
                                cx.stop_propagation();
                            }),
                        ),
                    )
                    .child(
                        icon_button(
                            &self.tokens,
                            Self::render_lucide_icon(
                                LucideIcon::X,
                                13.0,
                                rgb(self.tokens.ui.text_muted),
                            ),
                            IconButtonOptions::compact(24.0),
                        )
                        .id("knowledge-runbook-close")
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.close_runbook(cx);
                                cx.stop_propagation();
                            }),
                        ),
                    ),
            );

        let target_picker = self.runbook.target_picker_open.then(|| {
            let modern = self.tokens.is_modern_shell();
            let hover_bg = if modern {
                oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
            } else {
                rgb(self.tokens.ui.bg_hover)
            };
            let targets = (self.bindings.run_targets)(cx);
            let mut list = div()
                .w_full()
                .max_h(px(150.0))
                .id("knowledge-runbook-target-list")
                .overflow_y_scroll()
                .px(px(10.0))
                .py(px(6.0))
                .flex()
                .flex_wrap()
                .gap(px(6.0))
                .border_b_1()
                .border_color(if modern {
                    oxideterm_gpui_ui::hairline_divider_color(&self.tokens, false)
                } else {
                    rgb(self.tokens.ui.border)
                })
                .bg(rgb(self.tokens.ui.bg));

            for (index, option) in targets.into_iter().enumerate() {
                let is_selected = option.target == selected;
                let label = self.target_display_label(&option.target);
                let target_clone = option.target.clone();
                let tag_suffix = if option.connected {
                    format!(" ({})", self.i18n.t("ai.knowledge.runbook.connected"))
                } else {
                    String::new()
                };
                list = list.child(
                    div()
                        .id(("knowledge-runbook-target-opt", index))
                        .h(px(24.0))
                        .px(px(8.0))
                        .flex()
                        .items_center()
                        .gap(px(5.0))
                        .rounded(px(if modern {
                            self.tokens.radii.modern_capsule(24.0)
                        } else {
                            self.tokens.radii.sm
                        }))
                        .border_1()
                        .border_color(if is_selected {
                            if modern {
                                rgba((self.tokens.ui.accent << 8) | 0x45)
                            } else {
                                rgb(self.tokens.ui.accent)
                            }
                        } else if modern {
                            oxideterm_gpui_ui::control_border_color(&self.tokens)
                        } else {
                            rgb(self.tokens.ui.border)
                        })
                        .bg(if modern {
                            if is_selected {
                                rgba(
                                    (self.tokens.ui.accent << 8)
                                        | if self.tokens.ui.is_light() {
                                            0x1a
                                        } else {
                                            0x26
                                        },
                                )
                            } else {
                                oxideterm_gpui_ui::control_soft_fill_color(&self.tokens)
                            }
                        } else {
                            rgb(if is_selected {
                                self.tokens.ui.bg_active
                            } else {
                                self.tokens.ui.bg_secondary
                            })
                        })
                        .hover(move |style| style.bg(hover_bg))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.runbook.selected_target = Some(target_clone.clone());
                                this.runbook.target_picker_open = false;
                                cx.notify();
                                cx.stop_propagation();
                            }),
                        )
                        .when(option.connected, |pill| {
                            pill.child(
                                div()
                                    .size(px(6.0))
                                    .rounded_full()
                                    .bg(rgb(self.tokens.ui.success)),
                            )
                        })
                        .child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(self.tokens.ui.text))
                                .child(format!("{label}{tag_suffix}")),
                        ),
                );
            }
            list
        });

        let body = (!self.runbook.collapsed).then(|| {
            let mut content = div()
                .id("knowledge-runbook-output")
                .w_full()
                .max_h(px(220.0))
                .overflow_y_scroll()
                .px(px(12.0))
                .py(px(8.0))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .text_size(px(self.tokens.metrics.ui_text_xs));

            if self.runbook.running {
                content = content.child(
                    div()
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(self.i18n.t("ai.knowledge.runbook.running")),
                );
            } else if let Some(result) = &self.runbook.result {
                if let Some(code) = result.exit_code {
                    let ok = code == 0;
                    content = content.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.0))
                            .child(
                                div()
                                    .px(px(6.0))
                                    .py(px(1.0))
                                    .rounded(px(self.tokens.radii.sm))
                                    .bg(rgb(if ok {
                                        self.tokens.ui.bg_active
                                    } else {
                                        self.tokens.ui.bg_secondary
                                    }))
                                    .text_color(rgb(if ok {
                                        self.tokens.ui.success
                                    } else {
                                        self.tokens.ui.error
                                    }))
                                    .child(format!(
                                        "{}: {code}",
                                        self.i18n.t("ai.knowledge.runbook.exit_code")
                                    )),
                            )
                            .when(result.truncated, |row| {
                                row.child(
                                    div()
                                        .text_color(rgb(self.tokens.ui.text_muted))
                                        .child(self.i18n.t("ai.knowledge.runbook.truncated")),
                                )
                            }),
                    );
                }
                if let Some(error) = &result.error {
                    content = content.child(
                        div()
                            .text_color(rgb(self.tokens.ui.error))
                            .child(error.clone()),
                    );
                }
                if !result.stdout.is_empty() {
                    content = content.child(
                        div()
                            .text_color(rgb(self.tokens.ui.text))
                            .child(result.stdout.clone()),
                    );
                }
                if !result.stderr.is_empty() {
                    content = content.child(
                        div()
                            .text_color(rgb(self.tokens.ui.error))
                            .child(result.stderr.clone()),
                    );
                }
                if result.error.is_none() && result.stdout.is_empty() && result.stderr.is_empty() {
                    content = content.child(
                        div()
                            .text_color(rgb(self.tokens.ui.text_muted))
                            .child(self.i18n.t("ai.knowledge.runbook.no_output")),
                    );
                }
            } else {
                content = content.child(
                    div()
                        .text_color(rgb(self.tokens.ui.text_muted))
                        .child(self.i18n.t("ai.knowledge.runbook.ready_hint")),
                );
            }

            content
        });

        Some(
            div()
                .w_full()
                .flex_none()
                .flex()
                .flex_col()
                .border_t_1()
                .border_color(rgb(self.tokens.ui.border))
                .bg(color_for_background(
                    self.tokens.ui.bg_secondary,
                    self.has_background,
                    0x00,
                ))
                .child(header)
                .children(target_picker)
                .children(body)
                .into_any_element(),
        )
    }
}
