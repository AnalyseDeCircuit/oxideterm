use std::{rc::Rc, sync::Arc};

use gpui::{
    AnyElement, App, ClipboardItem, Context, Entity, MouseButton, Task, Window, div, prelude::*,
    px, rgb, rgba, svg,
};
use oxideterm_gpui_ui::{
    IconButtonOptions, StatusPillOptions, StatusTone, ToolbarButtonOptions,
    button::{ButtonRadius, ButtonVariant},
    control_border_color, control_field_fill_color, control_soft_fill_color,
    control_soft_hover_color, hairline_divider_color, icon_button,
    icons::LucideIcon,
    scroll::ScrollableElement,
    status_pill, toolbar_button,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

use super::KnowledgeWorkspaceView;
use crate::knowledge::editor::KnowledgePreviewSource;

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
    pub block_key: Option<String>,
    pub output_collapsed: bool,
    pub command: String,
    pub selected_target: Option<KnowledgeRunTarget>,
    pub target_picker_open: bool,
    pub running: bool,
    pub result: Option<KnowledgeRunResult>,
    pub active_task: Option<Task<()>>,
    pub run_generation: u64,
}

#[derive(Clone)]
struct InlineRunbookSnapshot {
    block_key: Option<String>,
    command: String,
    selected_target: KnowledgeRunTarget,
    target_picker_open: bool,
    targets: Vec<KnowledgeRunTargetOption>,
    running: bool,
    output_collapsed: bool,
    result: Option<KnowledgeRunResult>,
    tokens: ThemeTokens,
    i18n: I18n,
    has_background: bool,
}

impl KnowledgeWorkspaceView {
    fn notify_runbook_changed(&self, cx: &mut Context<Self>) {
        if let Some(editor) = self.state.read(cx).editor.clone() {
            editor.update(cx, |_, cx| cx.notify());
        }
        cx.notify();
    }

    pub fn open_runbook_command(&mut self, command: String, cx: &mut Context<Self>) {
        self.open_runbook_block(None, command, cx);
    }

    pub(super) fn open_runbook_block(
        &mut self,
        block_key: Option<String>,
        command: String,
        cx: &mut Context<Self>,
    ) {
        let trimmed = command.trim().to_string();
        if trimmed.is_empty() {
            return;
        }
        // Clicking RUN again on the already-open idle block toggles it closed.
        if self.runbook.open
            && !self.runbook.running
            && block_key.is_some()
            && self.runbook.block_key == block_key
        {
            self.close_runbook(cx);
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
        self.runbook.block_key = block_key;
        self.runbook.output_collapsed = false;
        self.runbook.command = trimmed;
        self.runbook.selected_target = Some(selected);
        self.runbook.target_picker_open = false;
        self.runbook.active_task = None;
        self.runbook.running = false;
        self.runbook.result = None;
        self.notify_runbook_changed(cx);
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
        self.runbook.output_collapsed = false;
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
                view.notify_runbook_changed(cx);
            });
        }));
        self.notify_runbook_changed(cx);
    }

    fn stop_runbook(&mut self, cx: &mut Context<Self>) {
        self.runbook.run_generation = self.runbook.run_generation.wrapping_add(1);
        self.runbook.active_task = None;
        self.runbook.running = false;
        self.notify_runbook_changed(cx);
    }

    pub(super) fn close_runbook(&mut self, cx: &mut Context<Self>) {
        if !self.runbook.open && self.runbook.active_task.is_none() {
            return;
        }
        self.runbook.run_generation = self.runbook.run_generation.wrapping_add(1);
        self.runbook.active_task = None;
        self.runbook.running = false;
        self.runbook.open = false;
        self.runbook.block_key = None;
        self.runbook.target_picker_open = false;
        self.notify_runbook_changed(cx);
    }

    fn toggle_runbook_target_picker(&mut self, cx: &mut Context<Self>) {
        self.runbook.target_picker_open = !self.runbook.target_picker_open;
        self.notify_runbook_changed(cx);
    }

    fn select_runbook_target(&mut self, target: KnowledgeRunTarget, cx: &mut Context<Self>) {
        self.runbook.selected_target = Some(target);
        self.runbook.target_picker_open = false;
        self.notify_runbook_changed(cx);
    }

    fn toggle_runbook_output_collapsed(&mut self, cx: &mut Context<Self>) {
        self.runbook.output_collapsed = !self.runbook.output_collapsed;
        self.notify_runbook_changed(cx);
    }

    fn open_runbook_in_terminal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self
            .runbook
            .selected_target
            .clone()
            .unwrap_or(KnowledgeRunTarget::LocalShell);
        let command = self.runbook.command.clone();
        self.runbook.target_picker_open = false;
        (self.bindings.open_runbook_in_terminal)(target, command, window, cx);
        self.notify_runbook_changed(cx);
    }

    pub(super) fn wrap_preview_source_for_runbook(
        &self,
        base: KnowledgePreviewSource,
        cx: &Context<Self>,
    ) -> KnowledgePreviewSource {
        let workspace = cx.entity();
        Rc::new(move |cx: &App| {
            let mut frame = base(cx)?;

            let run_workspace = workspace.clone();
            frame = frame.with_run_block_handler(Arc::new(move |block_key, code, window, cx| {
                let workspace = run_workspace.clone();
                window.defer(cx, move |_window, cx| {
                    workspace.update(cx, |view, cx| {
                        view.open_runbook_block(Some(block_key), code, cx);
                    });
                });
            }));

            let snapshot = {
                let view = workspace.read(cx);
                view.runbook.open.then(|| {
                    let targets = if view.runbook.target_picker_open {
                        (view.bindings.run_targets)(cx)
                    } else {
                        Vec::new()
                    };
                    InlineRunbookSnapshot {
                        block_key: view.runbook.block_key.clone(),
                        command: view.runbook.command.clone(),
                        selected_target: view
                            .runbook
                            .selected_target
                            .clone()
                            .unwrap_or(KnowledgeRunTarget::LocalShell),
                        target_picker_open: view.runbook.target_picker_open,
                        targets,
                        running: view.runbook.running,
                        output_collapsed: view.runbook.output_collapsed,
                        result: view.runbook.result.clone(),
                        tokens: view.tokens,
                        i18n: view.i18n.clone(),
                        has_background: view.has_background,
                    }
                })
            };

            if let Some(snapshot) = snapshot {
                let footer_workspace = workspace.clone();
                frame = frame.with_code_block_footer(Rc::new(move |scroll_key, code| {
                    let matches = match snapshot.block_key.as_deref() {
                        Some(active_key) => active_key == scroll_key,
                        None => code.trim() == snapshot.command,
                    };
                    matches
                        .then(|| render_inline_runbook_panel(&snapshot, footer_workspace.clone()))
                }));
            }

            Some(frame)
        })
    }
}

fn target_display_label(i18n: &I18n, target: &KnowledgeRunTarget) -> String {
    match target {
        KnowledgeRunTarget::LocalShell => i18n.t("ai.knowledge.runbook.local_shell"),
        KnowledgeRunTarget::ConnectedSsh { label, .. }
        | KnowledgeRunTarget::SavedSsh { label, .. } => {
            oxideterm_gpui_ui::mask_if_privacy_display_name(label, None)
        }
    }
}

fn render_inline_icon(icon: LucideIcon, size: f32, color: gpui::Rgba) -> AnyElement {
    svg()
        .path(icon.path())
        .size(px(size))
        .text_color(color)
        .into_any_element()
}

fn render_inline_runbook_panel(
    snapshot: &InlineRunbookSnapshot,
    workspace: Entity<KnowledgeWorkspaceView>,
) -> AnyElement {
    let tokens = &snapshot.tokens;
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let seam = if modern {
        hairline_divider_color(tokens, snapshot.has_background)
    } else {
        rgb(theme.border)
    };
    let pill_radius = if modern {
        tokens.radii.modern_capsule(24.0)
    } else {
        tokens.radii.sm
    };
    let icon_radius = if modern {
        tokens.radii.modern_scaled(5.0, 8.0)
    } else {
        tokens.radii.sm
    };
    let hover_bg = if modern {
        control_soft_hover_color(tokens)
    } else {
        rgb(theme.bg_hover)
    };
    let selected_label = target_display_label(&snapshot.i18n, &snapshot.selected_target);
    let selected_connected = matches!(
        snapshot.selected_target,
        KnowledgeRunTarget::ConnectedSsh { .. }
    );

    // Compact inline runner bar attached directly to the bottom of the code block.
    let bar = div()
        .w_full()
        .px(px(10.0))
        .py(px(7.0))
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .bg(if modern {
            control_field_fill_color(tokens)
        } else {
            rgb(theme.bg_secondary)
        })
        .child(
            div()
                .id("knowledge-runbook-target-trigger")
                .h(px(24.0))
                .px(px(9.0))
                .flex_none()
                .flex()
                .items_center()
                .gap(px(5.0))
                .rounded(px(pill_radius))
                .border_1()
                .border_color(if snapshot.target_picker_open {
                    rgba((theme.accent << 8) | 0x52)
                } else if modern {
                    control_border_color(tokens)
                } else {
                    rgb(theme.border)
                })
                .bg(if snapshot.target_picker_open {
                    rgba((theme.accent << 8) | 0x1A)
                } else if modern {
                    control_soft_fill_color(tokens)
                } else {
                    rgb(theme.bg)
                })
                .hover(move |style| style.bg(hover_bg))
                .cursor_pointer()
                .on_mouse_down(MouseButton::Left, {
                    let workspace = workspace.clone();
                    move |_event, _window, cx| {
                        workspace.update(cx, |view, cx| view.toggle_runbook_target_picker(cx));
                        cx.stop_propagation();
                    }
                })
                .when(selected_connected, |pill| {
                    pill.child(div().size(px(6.0)).rounded_full().bg(rgb(theme.success)))
                })
                .child(
                    div()
                        .max_w(px(180.0))
                        .truncate()
                        .text_size(px(tokens.metrics.ui_text_xs))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(theme.text))
                        .child(selected_label),
                )
                .child(render_inline_icon(
                    LucideIcon::ChevronDown,
                    12.0,
                    rgb(theme.text_muted),
                )),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap(px(6.0))
                .child(
                    toolbar_button(
                        tokens,
                        snapshot.i18n.t("ai.knowledge.runbook.open_terminal"),
                        Some(render_inline_icon(
                            LucideIcon::Terminal,
                            12.0,
                            rgb(theme.bg),
                        )),
                        ToolbarButtonOptions::compact_text(
                            ButtonVariant::Default,
                            ButtonRadius::Sm,
                            24.0,
                            10.0,
                            tokens.metrics.ui_text_xs,
                        ),
                    )
                    .rounded(px(pill_radius))
                    .id("knowledge-runbook-open-terminal")
                    .on_mouse_down(MouseButton::Left, {
                        let workspace = workspace.clone();
                        move |_event, window, cx| {
                            workspace.update(cx, |view, cx| {
                                view.open_runbook_in_terminal(window, cx);
                            });
                            cx.stop_propagation();
                        }
                    }),
                )
                .child(if snapshot.running {
                    toolbar_button(
                        tokens,
                        snapshot.i18n.t("ai.knowledge.runbook.stop"),
                        Some(render_inline_icon(
                            LucideIcon::Square,
                            11.0,
                            rgb(theme.error),
                        )),
                        ToolbarButtonOptions::compact_text(
                            ButtonVariant::Secondary,
                            ButtonRadius::Sm,
                            24.0,
                            9.0,
                            tokens.metrics.ui_text_xs,
                        ),
                    )
                    .rounded(px(pill_radius))
                    .id("knowledge-runbook-stop")
                    .on_mouse_down(MouseButton::Left, {
                        let workspace = workspace.clone();
                        move |_event, _window, cx| {
                            workspace.update(cx, |view, cx| view.stop_runbook(cx));
                            cx.stop_propagation();
                        }
                    })
                    .into_any_element()
                } else {
                    toolbar_button(
                        tokens,
                        snapshot.i18n.t("ai.knowledge.runbook.run"),
                        Some(render_inline_icon(
                            LucideIcon::Play,
                            11.0,
                            rgb(theme.text_heading),
                        )),
                        ToolbarButtonOptions::compact_text(
                            ButtonVariant::Secondary,
                            ButtonRadius::Sm,
                            24.0,
                            9.0,
                            tokens.metrics.ui_text_xs,
                        ),
                    )
                    .rounded(px(pill_radius))
                    .id("knowledge-runbook-execute")
                    .on_mouse_down(MouseButton::Left, {
                        let workspace = workspace.clone();
                        move |_event, _window, cx| {
                            workspace.update(cx, |view, cx| view.execute_runbook(cx));
                            cx.stop_propagation();
                        }
                    })
                    .into_any_element()
                })
                .child(
                    icon_button(
                        tokens,
                        render_inline_icon(LucideIcon::X, 13.0, rgb(theme.text_muted)),
                        IconButtonOptions {
                            hover_background: Some(hover_bg),
                            ..IconButtonOptions::opaque_toolbar(24.0, ButtonRadius::Sm)
                        },
                    )
                    .rounded(px(icon_radius))
                    .id("knowledge-runbook-close")
                    .on_mouse_down(MouseButton::Left, {
                        let workspace = workspace.clone();
                        move |_event, _window, cx| {
                            workspace.update(cx, |view, cx| view.close_runbook(cx));
                            cx.stop_propagation();
                        }
                    }),
                ),
        );

    let target_picker = snapshot.target_picker_open.then(|| {
        let mut list = div()
            .id("knowledge-runbook-target-list")
            .w_full()
            .max_h(px(140.0))
            .overflow_y_scrollbar()
            .stop_scroll_propagation()
            .px(px(10.0))
            .py(px(8.0))
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .border_t_1()
            .border_color(seam)
            .bg(if modern {
                control_field_fill_color(tokens)
            } else {
                rgb(theme.bg)
            });

        for (index, option) in snapshot.targets.iter().enumerate() {
            let is_selected = option.target == snapshot.selected_target;
            let label = target_display_label(&snapshot.i18n, &option.target);
            let target_clone = option.target.clone();
            let tag_suffix = if option.connected {
                format!(" ({})", snapshot.i18n.t("ai.knowledge.runbook.connected"))
            } else {
                String::new()
            };
            list = list.child(
                div()
                    .id(("knowledge-runbook-target-opt", index))
                    .h(px(24.0))
                    .px(px(9.0))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .rounded(px(pill_radius))
                    .border_1()
                    .border_color(if is_selected {
                        if modern {
                            rgba((theme.accent << 8) | 0x52)
                        } else {
                            rgb(theme.accent)
                        }
                    } else if modern {
                        control_border_color(tokens)
                    } else {
                        rgb(theme.border)
                    })
                    .bg(if modern {
                        if is_selected {
                            rgba((theme.accent << 8) | if theme.is_light() { 0x1a } else { 0x26 })
                        } else {
                            control_soft_fill_color(tokens)
                        }
                    } else {
                        rgb(if is_selected {
                            theme.bg_active
                        } else {
                            theme.bg_secondary
                        })
                    })
                    .hover(move |style| style.bg(hover_bg))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, {
                        let workspace = workspace.clone();
                        move |_event, _window, cx| {
                            let target = target_clone.clone();
                            workspace.update(cx, |view, cx| view.select_runbook_target(target, cx));
                            cx.stop_propagation();
                        }
                    })
                    .when(option.connected, |pill| {
                        pill.child(div().size(px(6.0)).rounded_full().bg(rgb(theme.success)))
                    })
                    .child(
                        div()
                            .text_size(px(tokens.metrics.ui_text_xs))
                            .text_color(rgb(if is_selected {
                                theme.accent
                            } else {
                                theme.text
                            }))
                            .child(format!("{label}{tag_suffix}")),
                    ),
            );
        }
        list
    });

    // Only render the inline output section when actively running or a result exists.
    let output_section = if snapshot.running {
        Some(
            div()
                .w_full()
                .px(px(10.0))
                .py(px(8.0))
                .border_t_1()
                .border_color(seam)
                .flex()
                .items_center()
                .gap(px(8.0))
                .text_size(px(tokens.metrics.ui_text_xs))
                .text_color(rgb(theme.text_muted))
                .child(div().size(px(6.0)).rounded_full().bg(rgb(theme.accent)))
                .child(snapshot.i18n.t("ai.knowledge.runbook.running"))
                .into_any_element(),
        )
    } else if let Some(result) = &snapshot.result {
        let copy_result = result.clone();
        let status_row = div()
            .w_full()
            .px(px(10.0))
            .py(px(6.0))
            .border_t_1()
            .border_color(seam)
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .bg(if modern {
                control_field_fill_color(tokens)
            } else {
                rgb(theme.bg_secondary)
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .when_some(result.exit_code, |row, code| {
                        row.child(status_pill(
                            tokens,
                            format!(
                                "{}: {code}",
                                snapshot.i18n.t("ai.knowledge.runbook.exit_code")
                            ),
                            StatusPillOptions::new(if code == 0 {
                                StatusTone::Success
                            } else {
                                StatusTone::Error
                            })
                            .compact(),
                        ))
                    })
                    .when(result.truncated, |row| {
                        row.child(status_pill(
                            tokens,
                            snapshot.i18n.t("ai.knowledge.runbook.truncated"),
                            StatusPillOptions::new(StatusTone::Warning).compact(),
                        ))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .child(
                        icon_button(
                            tokens,
                            render_inline_icon(LucideIcon::Copy, 12.0, rgb(theme.text_muted)),
                            IconButtonOptions {
                                hover_background: Some(hover_bg),
                                ..IconButtonOptions::opaque_toolbar(22.0, ButtonRadius::Sm)
                            },
                        )
                        .rounded(px(icon_radius))
                        .id("knowledge-runbook-copy")
                        .on_mouse_down(
                            MouseButton::Left,
                            move |_event, _window, cx| {
                                let mut combined = String::new();
                                if !copy_result.stdout.is_empty() {
                                    combined.push_str(&copy_result.stdout);
                                }
                                if !copy_result.stderr.is_empty() {
                                    if !combined.is_empty() && !combined.ends_with('\n') {
                                        combined.push('\n');
                                    }
                                    combined.push_str(&copy_result.stderr);
                                }
                                if let Some(err) = &copy_result.error {
                                    if !combined.is_empty() && !combined.ends_with('\n') {
                                        combined.push('\n');
                                    }
                                    combined.push_str(err);
                                }
                                cx.write_to_clipboard(ClipboardItem::new_string(combined));
                                cx.stop_propagation();
                            },
                        ),
                    )
                    .child(
                        icon_button(
                            tokens,
                            render_inline_icon(
                                if snapshot.output_collapsed {
                                    LucideIcon::ChevronRight
                                } else {
                                    LucideIcon::ChevronDown
                                },
                                12.0,
                                rgb(theme.text_muted),
                            ),
                            IconButtonOptions {
                                hover_background: Some(hover_bg),
                                ..IconButtonOptions::opaque_toolbar(22.0, ButtonRadius::Sm)
                            },
                        )
                        .rounded(px(icon_radius))
                        .id("knowledge-runbook-collapse")
                        .on_mouse_down(MouseButton::Left, {
                            let workspace = workspace.clone();
                            move |_event, _window, cx| {
                                workspace.update(cx, |view, cx| {
                                    view.toggle_runbook_output_collapsed(cx)
                                });
                                cx.stop_propagation();
                            }
                        }),
                    ),
            );

        let output_body = (!snapshot.output_collapsed).then(|| {
            let mut body = div()
                .id("knowledge-runbook-output")
                .w_full()
                .max_h(px(220.0))
                .overflow_y_scrollbar()
                .stop_scroll_propagation()
                .px(px(12.0))
                .py(px(9.0))
                .border_t_1()
                .border_color(seam)
                .bg(rgb(theme.bg))
                .flex()
                .flex_col()
                .gap(px(4.0))
                .font_family(tokens.metrics.markdown_code_font_family)
                .text_size(px(tokens.metrics.ui_text_xs))
                .line_height(px(18.0));

            if let Some(error) = &result.error {
                body = body.child(div().text_color(rgb(theme.error)).child(error.clone()));
            }
            if !result.stdout.is_empty() {
                body = body.child(
                    div()
                        .text_color(rgb(theme.text))
                        .child(result.stdout.clone()),
                );
            }
            if !result.stderr.is_empty() {
                body = body.child(
                    div()
                        .text_color(rgb(theme.error))
                        .child(result.stderr.clone()),
                );
            }
            if result.error.is_none() && result.stdout.is_empty() && result.stderr.is_empty() {
                body = body.child(
                    div()
                        .text_color(rgb(theme.text_muted))
                        .child(snapshot.i18n.t("ai.knowledge.runbook.no_output")),
                );
            }
            body
        });

        Some(
            div()
                .w_full()
                .flex()
                .flex_col()
                .child(status_row)
                .children(output_body)
                .into_any_element(),
        )
    } else {
        None
    };

    div()
        .w_full()
        .min_w_0()
        .flex()
        .flex_col()
        .border_t_1()
        .border_color(seam)
        .child(bar)
        .children(target_picker)
        .children(output_section)
        .into_any_element()
}
