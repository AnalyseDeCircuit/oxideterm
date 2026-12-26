// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
impl PanelView {
    pub(super) fn render_terminal_cwd_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let left = self.left();
        let search = self.host.input(PanelInput::Directory, cx);
        let context = self
            .terminal
            .read(cx)
            .cwd_browse_path()
            .map(str::to_string)
            .map(|path| self.render_terminal_cwd_context_row(path, cx));

        let loading = self.terminal.read(cx).cwd_picker_loading();
        let error = self.terminal.read(cx).cwd_picker_error();
        let body = if loading {
            self.render_terminal_cwd_message(
                LucideIcon::LoaderCircle,
                self.i18n.t("terminal.cwd.loading"),
            )
        } else if let Some(error) = error {
            let message = match error {
                terminal_cwd::TerminalCwdError::Unavailable => {
                    self.i18n.t("terminal.cwd.unavailable")
                }
                terminal_cwd::TerminalCwdError::RemoteListFailed => {
                    self.i18n.t("terminal.cwd.remote_list_failed")
                }
            };
            self.render_terminal_cwd_message(LucideIcon::AlertCircle, message)
        } else {
            let visible = self.terminal.read(cx).visible_cwd_entries();
            if visible.is_empty() {
                self.render_terminal_cwd_message(
                    LucideIcon::Search,
                    self.i18n.t("terminal.cwd.no_directories"),
                )
            } else {
                self.render_terminal_cwd_entry_list(visible, cx)
            }
        };

        directory::directory_panel(&self.tokens, left, search, context, body).into_any_element()
    }

    pub(super) fn render_terminal_cwd_entry_list(
        &self,
        visible: std::sync::Arc<[terminal_cwd::TerminalCwdVisibleEntry]>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let total = visible.len();
        let state = self.terminal.read(cx).cwd_list_state();
        let spec = terminal_cwd::terminal_cwd_list_spec();
        let workspace = cx.entity();
        directory::directory_list(state, spec, total, move |index, cx| {
            let Some(entry) = visible.get(index).cloned() else {
                return div().into_any_element();
            };
            workspace.update(cx, move |this, cx| {
                this.render_terminal_cwd_entry_row(entry, cx)
            })
        })
    }

    pub(super) fn render_terminal_cwd_context_row(
        &self,
        path: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let display_path = path.clone();
        let current_terminal_cwd = &self.current_path;
        let browsed_elsewhere = current_terminal_cwd.as_deref() != Some(path.as_str());
        let scope = self.terminal.read(cx).cwd_snapshot_scope();
        let mut trailing = Vec::new();
        if browsed_elsewhere {
            let switch_path = path.clone();
            trailing.push(self.workspace_tooltip_icon_button(
                LucideIcon::Check,
                12.0,
                rgb(theme.accent),
                directory::action_options(&self.tokens, true),
                self.i18n.t("terminal.cwd.switch_to_directory"),
                "terminal-cwd-context-switch",
                cx.listener(move |this, _event, window, cx| {
                    this.host
                        .dispatch(PanelAction::Switch(switch_path.clone(), true), window, cx);
                    cx.stop_propagation();
                }),
                cx,
            ));
        }
        trailing.push(self.render_terminal_cwd_context_action(
            LucideIcon::Copy,
            self.i18n.t("terminal.cwd.copy_path"),
            {
                let path = path.clone();
                move |this, _event, window, cx| {
                    this.host
                        .dispatch(PanelAction::Copy(path.clone()), window, cx);
                    cx.stop_propagation();
                }
            },
            cx,
        ));
        match scope {
            Some(CurrentDirectoryScope::Local) => {
                trailing.push(self.render_terminal_cwd_context_action(
                    LucideIcon::FolderOpen,
                    self.i18n.t("terminal.cwd.open_file_manager"),
                    {
                        move |this, _event, window, cx| {
                            this.host
                                .dispatch(PanelAction::OpenLocal(path.clone()), window, cx);
                            cx.stop_propagation();
                        }
                    },
                    cx,
                ));
            }
            Some(CurrentDirectoryScope::SshNode(node_id)) => {
                let target_node = NodeId::new(node_id);
                if self.allow_sftp {
                    trailing.push(self.render_terminal_cwd_context_action(
                        LucideIcon::Cloud,
                        self.i18n.t("terminal.cwd.open_sftp"),
                        {
                            let node_id = target_node.clone();
                            let path = path.clone();
                            move |this, _event, window, cx| {
                                this.host.dispatch(
                                    PanelAction::OpenSftp(node_id.clone(), path.clone()),
                                    window,
                                    cx,
                                );
                                cx.stop_propagation();
                            }
                        },
                        cx,
                    ));
                }
                if self.allow_ide {
                    trailing.push(self.render_terminal_cwd_context_action(
                        LucideIcon::FileCode,
                        self.i18n.t("terminal.cwd.open_ide"),
                        {
                            let node_id = target_node;
                            move |this, _event, window, cx| {
                                this.host.dispatch(
                                    PanelAction::OpenIde(node_id.clone(), path.clone()),
                                    window,
                                    cx,
                                );
                                cx.stop_propagation();
                            }
                        },
                        cx,
                    ));
                }
            }
            None => {}
        }
        directory::context_row(&self.tokens, self.mono_font.clone(), display_path, trailing)
    }

    pub(super) fn render_terminal_cwd_context_action(
        &self,
        icon: LucideIcon,
        tooltip: String,
        listener: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.workspace_tooltip_icon_button(
            icon,
            12.0,
            rgb(self.tokens.ui.text_muted),
            directory::action_options(&self.tokens, false),
            tooltip,
            "terminal-cwd-context-action",
            cx.listener(listener),
            cx,
        )
    }

    pub(super) fn render_terminal_cwd_entry_row(
        &self,
        entry: terminal_cwd::TerminalCwdVisibleEntry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let active = self.terminal.read(cx).cwd_path_highlighted(&entry.path);
        directory::directory_entry(
            &self.tokens,
            &self.i18n,
            self.mono_font.clone(),
            entry,
            active,
            Self::directory_action,
            cx,
        )
    }

    fn directory_action(
        &mut self,
        action: DirectoryAction<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            DirectoryAction::Highlight(path) => {
                if self
                    .terminal
                    .update(cx, |terminal, _| terminal.set_cwd_path_highlight(path))
                {
                    cx.notify();
                }
            }
            DirectoryAction::Browse(path) => {
                self.terminal
                    .update(cx, |terminal, cx| terminal.enter_cwd_directory(path, cx));
            }
            DirectoryAction::Insert(path) => {
                self.host
                    .dispatch(PanelAction::InsertPath(path), window, cx)
            }
            DirectoryAction::Switch(path, explicit) => {
                self.host
                    .dispatch(PanelAction::Switch(path, explicit), window, cx)
            }
            DirectoryAction::Hint(id, Some((label, p))) => {
                self.queue_workspace_tooltip(id.to_owned(), label, p.x.into(), p.y.into(), cx)
            }
            DirectoryAction::Hint(id, None) => self.clear_workspace_tooltip(id, cx),
        }
    }

    pub(super) fn render_terminal_cwd_message(
        &self,
        icon: LucideIcon,
        message: String,
    ) -> AnyElement {
        let icon = if matches!(icon, LucideIcon::LoaderCircle) {
            self.render_loading_icon("terminal-cwd-loading", 14., rgb(self.tokens.ui.text_muted))
        } else {
            Self::render_lucide_icon(icon, 14., rgb(self.tokens.ui.text_muted))
        };
        directory::directory_message(&self.tokens, icon, message)
    }

    pub(super) fn render_terminal_project_panel(&self, cx: &mut Context<Self>) -> AnyElement {
        let left = self.left();
        let git_root_disagreement = self
            .active_terminal_project_snapshot(cx)
            .and_then(|project| {
                self.active_terminal_git_snapshot(cx).and_then(|git| {
                    terminal_project_git_root_disagreement(project.root_path(), &git.repo_root)
                })
            });

        let mut panel = context_menu_pointer_event_boundary(
            command_panel(
                &self.tokens,
                CommandPanelOptions::new()
                    .width(TERMINAL_PROJECT_MENU_WIDTH)
                    .max_width_ratio(0.96)
                    .padding(SurfacePadding::Compact)
                    .terminal_owned(),
            )
            .gap(px(6.0))
            .absolute()
            // Anchor cleanly above the 32px command bar with the shared popover gap.
            .bottom(px(TERMINAL_COMMAND_BAR_POPOVER_BOTTOM))
            .left(px(left))
            .occlude()
            .text_size(px(12.0))
            .on_mouse_down(MouseButton::Left, |_event, _window, cx| {
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Right, |_event, _window, cx| {
                cx.stop_propagation();
            }),
        )
        .child(self.host.input(PanelInput::Project, cx));

        let body = if let Some(snapshot) = self.active_terminal_project_snapshot(cx) {
            panel = panel.child(
                self.render_terminal_project_header(&snapshot, git_root_disagreement.as_deref()),
            );
            let tasks = self
                .project_key
                .as_ref()
                .map(|key| self.terminal.read(cx).visible_project_tasks(key))
                .unwrap_or_default();
            if tasks.is_empty() {
                self.render_terminal_project_message(
                    LucideIcon::Search,
                    self.i18n.t("terminal.project.no_tasks"),
                )
            } else {
                self.render_terminal_project_task_list(tasks, cx)
            }
        } else {
            self.render_terminal_project_message(
                LucideIcon::AlertCircle,
                self.i18n.t("terminal.project.no_project"),
            )
        };
        panel = panel.child(body);
        panel.into_any_element()
    }

    pub(super) fn render_terminal_project_header(
        &self,
        snapshot: &ProjectSnapshot,
        git_root_disagreement: Option<&str>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let mono_font = self.mono_font.clone();
        div()
            .w_full()
            .min_w_0()
            .px(px(6.0))
            .pb(px(6.0))
            .border_b_1()
            .border_color(rgba((theme.border << 8) | 0x66))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(Self::render_lucide_icon(
                        LucideIcon::Folder,
                        13.0,
                        rgb(theme.text_muted),
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(mono_font.clone())
                            .text_size(px(11.5))
                            .text_color(rgb(theme.text_secondary))
                            .child(snapshot.root_path().to_string()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(10.5))
                            .text_color(rgb(theme.text_muted))
                            .child(snapshot.display_label()),
                    ),
            )
            .when_some(git_root_disagreement, |col, git_root| {
                col.child(
                    div()
                        .pl(px(19.0))
                        .truncate()
                        .font_family(mono_font)
                        .text_size(px(10.5))
                        .text_color(rgb(theme.text_muted))
                        .child(format!(
                            "{}: {git_root}",
                            self.i18n.t("terminal.project.git_root")
                        )),
                )
            })
            .into_any_element()
    }

    pub(super) fn render_terminal_project_task_list(
        &self,
        tasks: std::sync::Arc<[std::sync::Arc<ProjectTask>]>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let state = self.terminal.read(cx).project_list_state();
        let owner = cx.entity();
        let spec = oxideterm_gpui_ui::virtual_list::TauriVirtualListSpec::new(px(52.), 5);
        directory::directory_list(state, spec, tasks.len(), move |index, cx| {
            owner.update(cx, |view, cx| {
                let task = &tasks[index];
                let group = task.group();
                let row = view.render_terminal_project_task_row(task.as_ref().clone(), cx);
                if index > 0 && tasks[index - 1].group() == group {
                    return row;
                }
                div()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(
                        div()
                            .px(px(6.0))
                            .pb(px(1.0))
                            .flex()
                            .items_center()
                            .gap(px(5.0))
                            .text_size(px(11.0))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(view.tokens.ui.text_muted))
                            .child(Self::render_lucide_icon(
                                terminal_project_group_icon(group),
                                12.0,
                                rgb(view.tokens.ui.text_muted),
                            ))
                            .child(view.i18n.t(terminal_project_group_label_key(group))),
                    )
                    .child(row)
                    .into_any_element()
            })
        })
    }

    pub(super) fn render_terminal_project_task_row(
        &self,
        task: ProjectTask,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let mono_font = self.mono_font.clone();
        let active = self.terminal.read(cx).project_task_highlighted(task.id());
        let task_id = task.id().to_string();
        let task_label = task.label().to_string();
        let task_command = task.command().to_string();
        let task_source = task.source().display_name();
        let insert_task = task.clone();
        let row_task = task;
        let insert_tooltip_id = format!("terminal-project-insert-{task_id}");
        let insert_tooltip_label = self.i18n.t("terminal.ai.insert");
        let insert_element_id = terminal_cwd_browse_element_id(&task_id);

        div()
            .w_full()
            .rounded(px(self.tokens.radii.sm))
            .px(px(8.0))
            .py(px(5.0))
            .flex()
            .flex_col()
            .gap(px(2.0))
            .cursor_pointer()
            .bg(if active {
                rgba((theme.bg_hover << 8) | 0xb3)
            } else {
                rgba(0x00000000)
            })
            .hover(move |style| style.bg(rgba((theme.bg_hover << 8) | 0xb3)))
            .on_mouse_move(cx.listener({
                move |this, _event: &MouseMoveEvent, _window, cx| {
                    if this.terminal.update(cx, |terminal, _cx| {
                        terminal.set_project_task_highlight(&task_id)
                    }) {
                        cx.notify();
                    }
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event: &MouseDownEvent, window, cx| {
                    this.host
                        .dispatch(PanelAction::Run(row_task.clone()), window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(Self::render_lucide_icon(
                        LucideIcon::FilePlay,
                        13.0,
                        if active {
                            rgb(theme.accent)
                        } else {
                            rgb(theme.text_muted)
                        },
                    ))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.5))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(if active {
                                rgb(theme.accent)
                            } else {
                                rgb(theme.text)
                            })
                            .child(task_label),
                    )
                    .child(status_pill(
                        &self.tokens,
                        task_source,
                        StatusPillOptions::new(StatusTone::Neutral).compact(),
                    ))
                    .when(active, |row| {
                        row.child(
                            div()
                                .size(px(20.0))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(self.tokens.radii.sm))
                                .id(("terminal-project-insert-task", insert_element_id))
                                .hover(move |style| style.bg(rgba((theme.accent << 8) | 0x26)))
                                .on_mouse_move({
                                    let tooltip_id = insert_tooltip_id.clone();
                                    let tooltip_label = insert_tooltip_label;
                                    cx.listener(move |this, event: &MouseMoveEvent, _window, cx| {
                                        this.queue_workspace_tooltip(
                                            tooltip_id.clone(),
                                            tooltip_label.clone(),
                                            f32::from(event.position.x) + 12.0,
                                            f32::from(event.position.y) + 16.0,
                                            cx,
                                        );
                                    })
                                })
                                .on_hover(cx.listener({
                                    let tooltip_id = insert_tooltip_id.clone();
                                    move |this, hovered: &bool, _window, cx| {
                                        if !*hovered {
                                            this.clear_workspace_tooltip(&tooltip_id, cx);
                                        }
                                    }
                                }))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _event, window, cx| {
                                        this.clear_workspace_tooltip(&insert_tooltip_id, cx);
                                        this.host.dispatch(
                                            PanelAction::InsertTask(insert_task.clone()),
                                            window,
                                            cx,
                                        );
                                        cx.stop_propagation();
                                    }),
                                )
                                .child(Self::render_lucide_icon(
                                    LucideIcon::Terminal,
                                    12.0,
                                    rgb(theme.text_secondary),
                                )),
                        )
                    }),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .pl(px(19.0))
                    .truncate()
                    .font_family(mono_font)
                    .text_size(px(11.5))
                    .text_color(if active {
                        rgba((theme.accent << 8) | 0xd9)
                    } else {
                        rgb(theme.text_muted)
                    })
                    .child(task_command),
            )
            .into_any_element()
    }

    pub(super) fn render_terminal_project_message(
        &self,
        icon: LucideIcon,
        message: String,
    ) -> AnyElement {
        div()
            .rounded(px(self.tokens.radii.md))
            .border_1()
            .border_color(rgba((self.tokens.ui.border << 8) | 0x66))
            .bg(rgba((self.tokens.ui.bg_panel << 8) | 0x4d))
            .p(px(10.0))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.0))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(Self::render_lucide_icon(
                icon,
                14.0,
                rgb(self.tokens.ui.text_muted),
            ))
            .child(message)
            .into_any_element()
    }
}

fn terminal_project_git_root_disagreement(project_root: &str, git_root: &str) -> Option<String> {
    let project_root = project_root.trim();
    let git_root = git_root.trim();
    if project_root.is_empty() || git_root.is_empty() {
        return None;
    }

    // Project detection is manifest-based while Git detection is repository
    // based. Compare normalized display paths so nested packages surface their
    // distinct Git root without rewriting the project root.
    (terminal_display_path_key(project_root) != terminal_display_path_key(git_root))
        .then(|| git_root.to_string())
}

fn terminal_display_path_key(path: &str) -> String {
    let mut path = path.trim().replace('\\', "/");
    while path.len() > 1 && path.ends_with('/') {
        path.pop();
    }
    path
}

#[cfg(test)]
mod terminal_project_git_root_tests {
    use super::terminal_project_git_root_disagreement;

    #[test]
    fn project_git_root_disagreement_compares_normalized_roots() {
        for (project, git, expected) in [
            ("/repo/app/", "/repo/app", None),
            ("/repo/app", "/repo", Some("/repo")),
        ] {
            assert_eq!(
                terminal_project_git_root_disagreement(project, git).as_deref(),
                expected
            );
        }
    }
}
