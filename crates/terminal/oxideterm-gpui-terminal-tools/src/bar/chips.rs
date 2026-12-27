// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
fn ssh_latency_display(
    sample: oxideterm_ssh::SshLatencySnapshot,
    i18n: &oxideterm_i18n::I18n,
) -> (String, StatusTone, String) {
    use oxideterm_ssh::SshLatencySnapshot::*;
    let (label, tone, key) = match sample {
        Measured {
            millis,
            measured_at,
        } => {
            let tone = match millis {
                0..100 => StatusTone::Success,
                100..300 => StatusTone::Warning,
                _ => StatusTone::Error,
            };
            // Bound the toolbar label; the tooltip retains the exact measurement.
            // Truncate tenths so 999.999 seconds does not round into an extra digit.
            let label = match millis {
                0..1000 => format!("{millis} ms"),
                1000..1_000_000 => format!("{}.{:01} s", millis / 1000, millis % 1000 / 100),
                _ => "≥1000 s".into(),
            };
            let detail = i18n
                .t("terminal.ssh_latency.measured")
                .replace("{{millis}}", &millis.to_string())
                .replace("{{seconds}}", &measured_at.elapsed().as_secs().to_string());
            return (label, tone, detail);
        }
        Timeout => (
            format!(">{} s", oxideterm_ssh::SSH_LATENCY_TIMEOUT.as_secs()),
            StatusTone::Error,
            "terminal.ssh_latency.timeout",
        ),
        Pending => (
            "…".into(),
            StatusTone::Neutral,
            "terminal.ssh_latency.pending",
        ),
        Unavailable => (
            "—".into(),
            StatusTone::Neutral,
            "terminal.ssh_latency.unavailable",
        ),
        Unsupported => (
            "—".into(),
            StatusTone::Neutral,
            "terminal.ssh_latency.unsupported",
        ),
        Stale => (
            "—".into(),
            StatusTone::Neutral,
            "terminal.ssh_latency.stale",
        ),
    };
    let detail = i18n.t(key).replace(
        "{{seconds}}",
        &oxideterm_ssh::SSH_LATENCY_TIMEOUT.as_secs().to_string(),
    );
    (label, tone, detail)
}

impl BarView {
    pub(super) fn terminal_command_action_button(
        &self,
        icon: LucideIcon,
        icon_color: Rgba,
        disabled: bool,
        background: Option<Rgba>,
        tooltip_id: &'static str,
        tooltip_title: String,
        listener: impl Fn(&mut BarEvents, &MouseDownEvent, &mut Window, &mut Context<BarEvents>)
        + 'static,
        cx: &mut Context<BarEvents>,
    ) -> gpui::Stateful<gpui::Div> {
        oxideterm_gpui_command_sender::toolbar::action_button(
            &self.tokens,
            icon,
            icon_color,
            disabled,
            background,
            tooltip_id,
            tooltip_title,
            listener,
            BarEvents::toolbar_hint,
            cx,
        )
    }

    pub(super) fn render_terminal_latency_indicator(
        &self,
        target_label: String,
        latency: Option<oxideterm_ssh::SshLatencySnapshot>,
        cx: &mut Context<BarEvents>,
    ) -> Option<AnyElement> {
        let modern = self.tokens.is_modern_shell();
        let chip_style = ContextChipOptions::new();
        latency.map(|sample| {
            let (label, tone, detail) = ssh_latency_display(sample, &self.i18n);
            let tooltip_id = "terminal-command-ssh-latency";
            let tooltip_title = format!("{target_label}\n{detail}");
            div()
                .id(tooltip_id)
                .h(px(chip_style.height))
                .px(px(if modern { 7.0 } else { 2.0 }))
                .when(modern, |pill| {
                    pill.rounded(px(self.tokens.radii.modern_capsule(chip_style.height)))
                        .bg(
                            oxideterm_gpui_command_sender::dock::modern_context_chip_fill(
                                &self.tokens,
                                false,
                            ),
                        )
                })
                .flex_none()
                .flex()
                .items_center()
                .whitespace_nowrap()
                .font_family(self.mono_font.clone())
                .text_size(px(chip_style.font_size))
                .text_color(oxideterm_gpui_ui::status_pill_colors(&self.tokens, tone, false).text)
                .child(label)
                .on_mouse_move(
                    cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                        this.queue_workspace_tooltip(
                            tooltip_id,
                            tooltip_title.clone(),
                            f32::from(event.position.x) + 12.0,
                            f32::from(event.position.y) + 16.0,
                            cx,
                        );
                    }),
                )
                .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                    if !*hovered {
                        this.clear_workspace_tooltip(tooltip_id, cx);
                    }
                }))
                .into_any_element()
        })
    }

    pub(super) fn render_terminal_cwd_chip(
        &self,
        snapshot: Option<CurrentDirectorySnapshot>,
        host: Option<String>,
        pending: bool,
        cx: &mut Context<BarEvents>,
    ) -> AnyElement {
        let active = self.terminal.read(cx).cwd_picker_open();
        let workspace = cx.entity();
        let tooltip_id = "terminal-cwd-chip";
        let tooltip_label = terminal_cwd_chip_tooltip(snapshot.as_ref(), host, &self.i18n);
        let path = snapshot
            .as_ref()
            .map(|snapshot| terminal_cwd_chip_label(snapshot.path()))
            .unwrap_or_else(|| "...".to_string());
        select_anchor_probe(
            SelectAnchorId::TerminalCwdMenu,
            directory::directory_chip(&self.tokens, path, active, pending)
                .on_mouse_move(
                    cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                        if this.terminal.read(cx).cwd_picker_open() {
                            this.clear_workspace_tooltip(tooltip_id, cx);
                            return;
                        }
                        this.queue_workspace_tooltip(
                            tooltip_id,
                            tooltip_label.clone(),
                            f32::from(event.position.x) + 12.0,
                            f32::from(event.position.y) + 16.0,
                            cx,
                        );
                    }),
                )
                .on_hover(cx.listener(move |this, hovered: &bool, _window, cx| {
                    if !*hovered {
                        this.clear_workspace_tooltip(tooltip_id, cx);
                    }
                }))
                .font_family(self.mono_font.clone())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _event, _window, cx| {
                        this.clear_workspace_tooltip("terminal-cwd-chip", cx);
                        this.host.event(BarEvent::Directory, cx);
                        cx.stop_propagation();
                    }),
                ),
            move |anchor, _window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.update_select_anchor(anchor, cx);
                });
            },
        )
        .into_any_element()
    }

    pub(super) fn render_terminal_git_chip(
        &self,
        snapshot: &oxideterm_environment::GitRepositorySnapshot,
        cx: &mut Context<BarEvents>,
    ) -> AnyElement {
        let label = if snapshot.branch.is_detached() {
            format!("detached {}", snapshot.branch.display_text())
        } else {
            snapshot.branch.display_text().to_string()
        };
        let status = &snapshot.status;
        let ahead = status.ahead();
        let behind = status.behind();
        let conflicts = status.conflicts();
        let changed = status
            .staged()
            .saturating_add(status.modified())
            .saturating_add(status.untracked());
        let workspace = cx.entity();
        let theme = self.tokens.ui;
        let active = self.terminal.read(cx).git_panel_open();
        let foreground = if active {
            rgb(theme.accent)
        } else {
            rgb(theme.text_secondary)
        };
        let mut trailing: Vec<AnyElement> = Vec::new();
        if ahead > 0 {
            trailing.push(
                self.render_terminal_git_status_badge(
                    LucideIcon::ArrowUp,
                    ahead,
                    rgb(theme.success),
                )
                .into_any_element(),
            );
        }
        if behind > 0 {
            trailing.push(
                self.render_terminal_git_status_badge(
                    LucideIcon::ArrowDown,
                    behind,
                    rgb(theme.info),
                )
                .into_any_element(),
            );
        }
        if changed > 0 {
            trailing.push(
                self.render_terminal_git_status_badge(
                    LucideIcon::Pencil,
                    changed,
                    rgb(theme.warning),
                )
                .into_any_element(),
            );
        }
        if conflicts > 0 {
            trailing.push(
                self.render_terminal_git_status_badge(
                    LucideIcon::AlertTriangle,
                    conflicts,
                    rgb(theme.error),
                )
                .into_any_element(),
            );
        }

        let modern = self.tokens.is_modern_shell();
        let chip_bg = if modern {
            oxideterm_gpui_command_sender::dock::modern_context_chip_fill(&self.tokens, active)
        } else {
            rgba(0x00000000)
        };
        let chip_hover = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
        } else {
            rgba((theme.success << 8) | 0x26)
        };
        select_anchor_probe(
            SelectAnchorId::TerminalGitBranchMenu,
            context_chip(
                &self.tokens,
                ContextChipOptions::new()
                    .height(if modern { 22.0 } else { 20.0 })
                    .padding_x(if modern { 8.0 } else { 6.0 })
                    .max_width(TERMINAL_COMMAND_CONTEXT_CHIP_MAX_WIDTH)
                    .radius(ButtonRadius::Sm)
                    .border_color(rgba(0x00000000))
                    .background_color(chip_bg)
                    .text_color(foreground)
                    .hover_background_color(chip_hover),
                Some(Self::render_lucide_icon(
                    LucideIcon::GitFork,
                    12.0,
                    foreground,
                )),
                div()
                    .min_w(px(0.0))
                    .truncate()
                    .child(label)
                    .into_any_element(),
                trailing,
            )
            .when(modern, |chip| {
                chip.rounded(px(self.tokens.radii.modern_capsule(22.0)))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.host.event(BarEvent::Git, cx);
                    cx.stop_propagation();
                }),
            ),
            move |anchor, _window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.update_select_anchor(anchor, cx);
                });
            },
        )
        .into_any_element()
    }

    pub(super) fn render_terminal_git_status_badge(
        &self,
        icon: LucideIcon,
        count: u32,
        color: Rgba,
    ) -> gpui::Div {
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(2.0))
            .text_color(color)
            .child(Self::render_lucide_icon(icon, 10.0, color))
            .child(count.to_string())
    }

    pub(super) fn render_terminal_project_chip(
        &self,
        snapshot: &ProjectSnapshot,
        cx: &mut Context<BarEvents>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let active = self.terminal.read(cx).project_panel_open();
        let workspace = cx.entity();
        let label = snapshot.display_label();
        let task_count = snapshot.task_count();
        let foreground = if active {
            rgb(theme.accent)
        } else {
            rgb(theme.text_secondary)
        };
        let mut trailing: Vec<AnyElement> = Vec::new();
        if task_count > 0 {
            trailing.push(
                div()
                    .flex_none()
                    .px(px(4.0))
                    .font_family(self.mono_font.clone())
                    .child(task_count.to_string())
                    .into_any_element(),
            );
        }

        let modern = self.tokens.is_modern_shell();
        let chip_bg = if modern {
            oxideterm_gpui_command_sender::dock::modern_context_chip_fill(&self.tokens, active)
        } else {
            rgba(0x00000000)
        };
        select_anchor_probe(
            SelectAnchorId::TerminalProjectMenu,
            context_chip(
                &self.tokens,
                ContextChipOptions::new()
                    .height(if modern { 22.0 } else { 20.0 })
                    .padding_x(if modern { 8.0 } else { 6.0 })
                    .max_width(TERMINAL_COMMAND_PROJECT_CHIP_MAX_WIDTH)
                    .radius(ButtonRadius::Sm)
                    .border_color(rgba(0x00000000))
                    .background_color(chip_bg)
                    .text_color(foreground)
                    .hover_background_color(oxideterm_gpui_ui::control_soft_hover_color(
                        &self.tokens,
                    )),
                Some(Self::render_lucide_icon(
                    LucideIcon::ListChecks,
                    12.0,
                    foreground,
                )),
                div()
                    .min_w(px(0.0))
                    .truncate()
                    .child(label)
                    .into_any_element(),
                trailing,
            )
            .when(modern, |chip| {
                chip.rounded(px(self.tokens.radii.modern_capsule(22.0)))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _event, _window, cx| {
                    this.host.event(BarEvent::Project, cx);
                    cx.stop_propagation();
                }),
            ),
            move |anchor, _window, cx| {
                let _ = workspace.update(cx, |this, cx| {
                    this.update_select_anchor(anchor, cx);
                });
            },
        )
        .into_any_element()
    }
}
use oxideterm_gpui_command_sender::cwd::chip_label as terminal_cwd_chip_label;

fn terminal_cwd_chip_tooltip(
    snapshot: Option<&CurrentDirectorySnapshot>,
    host: Option<String>,
    i18n: &I18n,
) -> String {
    let Some(snapshot) = snapshot else {
        return i18n.t("terminal.cwd.unavailable");
    };
    let scope = match snapshot.scope() {
        CurrentDirectoryScope::Local => i18n.t("terminal.cwd.scope_local"),
        CurrentDirectoryScope::SshNode(_) => i18n.t("terminal.cwd.scope_ssh"),
    };
    let source = match snapshot.source() {
        CurrentDirectorySource::ProcessFallback => i18n.t("terminal.cwd.source_process"),
        CurrentDirectorySource::SessionDefault => i18n.t("terminal.cwd.source_manual"),
        CurrentDirectorySource::UserAction => i18n.t("terminal.cwd.source_manual"),
        CurrentDirectorySource::VisibleText => i18n.t("terminal.cwd.source_manual"),
        CurrentDirectorySource::ShellIntegration => i18n.t("terminal.cwd.source_shell"),
    };
    let quality = match snapshot.source() {
        CurrentDirectorySource::ProcessFallback => i18n.t("terminal.cwd.quality_process"),
        CurrentDirectorySource::SessionDefault => i18n.t("terminal.cwd.quality_manual"),
        CurrentDirectorySource::UserAction => i18n.t("terminal.cwd.quality_manual"),
        CurrentDirectorySource::VisibleText => i18n.t("terminal.cwd.quality_manual"),
        CurrentDirectorySource::ShellIntegration => i18n.t("terminal.cwd.quality_cwd_only"),
    };
    let mut lines = vec![
        snapshot.path().to_string(),
        format!("{scope} · {source} · {quality}"),
    ];
    if let Some(host) = host.filter(|host| !host.trim().is_empty()) {
        lines.push(format!("{}: {host}", i18n.t("terminal.cwd.host")));
    }
    lines.join("\n")
}
