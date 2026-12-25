// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
#[derive(Clone, Copy)]
enum TerminalGitPathGroup {
    Conflict,
    Staged,
    Worktree,
}

impl TerminalGitPathGroup {
    fn label_key(self) -> &'static str {
        match self {
            Self::Conflict => "terminal.git.group_conflicts",
            Self::Staged => "terminal.git.group_staged",
            Self::Worktree => "terminal.git.group_modified",
        }
    }

    fn icon(self) -> LucideIcon {
        match self {
            Self::Conflict => LucideIcon::AlertTriangle,
            Self::Staged => LucideIcon::CheckCircle,
            Self::Worktree => LucideIcon::Pencil,
        }
    }

    fn color(self, ui: oxideterm_theme::AppUiColors) -> Rgba {
        match self {
            Self::Conflict => rgb(ui.error),
            Self::Staged => rgb(ui.success),
            Self::Worktree => rgb(ui.warning),
        }
    }

    fn bulk_action(self) -> Option<TerminalGitRepositoryAction> {
        match self {
            Self::Conflict => None,
            Self::Staged => Some(TerminalGitRepositoryAction::UnstageAll),
            Self::Worktree => Some(TerminalGitRepositoryAction::StageAll),
        }
    }
}

#[derive(Clone, Copy)]
enum TerminalGitPathState {
    Conflict,
    Staged,
    Modified,
    Untracked,
}

impl TerminalGitPathState {
    fn from_path(path: &GitChangedPath, group: TerminalGitPathGroup) -> Self {
        match group {
            TerminalGitPathGroup::Conflict => Self::Conflict,
            TerminalGitPathGroup::Staged => Self::Staged,
            TerminalGitPathGroup::Worktree if path.untracked() => Self::Untracked,
            TerminalGitPathGroup::Worktree => Self::Modified,
        }
    }

    fn label_key(self) -> &'static str {
        match self {
            Self::Conflict => "terminal.git.path_state_conflict",
            Self::Staged => "terminal.git.path_state_staged",
            Self::Modified => "terminal.git.path_state_modified",
            Self::Untracked => "terminal.git.path_state_untracked",
        }
    }

    fn color(self, ui: oxideterm_theme::AppUiColors) -> Rgba {
        match self {
            Self::Conflict => rgb(ui.error),
            Self::Staged => rgb(ui.success),
            Self::Modified => rgb(ui.warning),
            Self::Untracked => rgb(ui.info),
        }
    }

    fn primary_action(self) -> TerminalGitPathAction {
        match self {
            Self::Staged => TerminalGitPathAction::DiffStaged,
            Self::Modified => TerminalGitPathAction::Diff,
            Self::Conflict | Self::Untracked => TerminalGitPathAction::Open,
        }
    }

    fn row_actions(self) -> &'static [TerminalGitPathAction] {
        match self {
            Self::Conflict => &[
                TerminalGitPathAction::Ours,
                TerminalGitPathAction::Theirs,
                TerminalGitPathAction::Stage,
            ],
            Self::Staged => &[TerminalGitPathAction::Unstage],
            Self::Modified | Self::Untracked => &[TerminalGitPathAction::Stage],
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
pub(super) struct TerminalGitPathLabel<'a> {
    pub(super) file_name: &'a str,
    parent_path: Option<&'a str>,
}

pub(super) fn terminal_git_path_label(path: &str) -> TerminalGitPathLabel<'_> {
    let path_without_trailing_separator = path.trim_end_matches('/').trim_end_matches('\\');
    let normalized_path = if path_without_trailing_separator.is_empty() {
        path
    } else {
        path_without_trailing_separator
    };
    let separator_index = match (normalized_path.rfind('/'), normalized_path.rfind('\\')) {
        (Some(left), Some(right)) => Some(left.max(right)),
        (Some(index), None) | (None, Some(index)) => Some(index),
        (None, None) => None,
    };

    match separator_index {
        Some(index) if index + 1 < normalized_path.len() => TerminalGitPathLabel {
            file_name: &normalized_path[index + 1..],
            parent_path: (index > 0).then_some(&normalized_path[..index]),
        },
        _ => TerminalGitPathLabel {
            file_name: normalized_path,
            parent_path: None,
        },
    }
}

fn terminal_git_path_action_icon(action: TerminalGitPathAction) -> LucideIcon {
    match action {
        TerminalGitPathAction::Stage => LucideIcon::Plus,
        TerminalGitPathAction::Unstage => LucideIcon::RotateCcw,
        TerminalGitPathAction::Diff | TerminalGitPathAction::DiffStaged => LucideIcon::FileText,
        TerminalGitPathAction::Open => LucideIcon::ExternalLink,
        TerminalGitPathAction::Ours => LucideIcon::ChevronLeft,
        TerminalGitPathAction::Theirs => LucideIcon::ChevronRight,
    }
}

impl PanelView {
    pub(super) fn render_terminal_git_path_list(
        &self,
        paths: Vec<GitChangedPath>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let paths = paths.into_iter().take(80).collect::<Vec<_>>();
        let mut list = div().flex().flex_col().gap(px(8.0));
        list = self.append_terminal_git_path_group(
            list,
            TerminalGitPathGroup::Conflict,
            paths.iter().filter(|path| path.conflict()).cloned(),
            cx,
        );
        list = self.append_terminal_git_path_group(
            list,
            TerminalGitPathGroup::Staged,
            paths
                .iter()
                .filter(|path| path.staged() && !path.conflict())
                .cloned(),
            cx,
        );
        list = self.append_terminal_git_path_group(
            list,
            TerminalGitPathGroup::Worktree,
            paths
                .iter()
                .filter(|path| (path.modified() || path.untracked()) && !path.conflict())
                .cloned(),
            cx,
        );
        list.into_any_element()
    }

    fn append_terminal_git_path_group(
        &self,
        list: gpui::Div,
        group: TerminalGitPathGroup,
        paths: impl Iterator<Item = GitChangedPath>,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let paths = paths.collect::<Vec<_>>();
        if paths.is_empty() {
            return list;
        }

        let group_label = self.i18n.t(group.label_key());
        let mut header = div()
            .h(px(28.0))
            .px(px(6.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .border_b_1()
            .border_color(rgba((self.tokens.ui.border << 8) | 0x40))
            .text_size(px(self.tokens.metrics.ui_text_2xs))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(rgb(self.tokens.ui.text))
            .child(Self::render_lucide_icon(
                group.icon(),
                12.0,
                group.color(self.tokens.ui),
            ))
            .child(div().flex_1().min_w(px(0.0)).child(group_label.clone()));
        if let Some(action) = group.bulk_action() {
            header = header.child(self.render_terminal_git_repository_icon_action_button(
                action,
                group_label,
                cx,
            ));
        }
        header = header.child(
            self.render_terminal_git_group_count(paths.len() as u32, group.color(self.tokens.ui)),
        );

        // One containment level is enough: section headers own the grouping,
        // while rows stay flat and dense like a source-control sidebar.
        let mut group_rows = div().flex().flex_col();
        for path in paths {
            group_rows = group_rows.child(self.render_terminal_git_path_row(path, group, cx));
        }
        list.child(div().flex().flex_col().child(header).child(group_rows))
    }

    fn render_terminal_git_path_row(
        &self,
        path: GitChangedPath,
        group: TerminalGitPathGroup,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let path_value = path.path().to_string();
        let display_path = terminal_git_path_label(&path_value);
        let file_name = display_path.file_name.to_string();
        let parent_path = display_path.parent_path.map(str::to_string);
        let original_path = path.original_path().map(str::to_string);
        let state = TerminalGitPathState::from_path(&path, group);
        let primary_action = state.primary_action();
        let primary_path = path_value.clone();
        let mut row = div()
            .h(px(30.0))
            .px(px(6.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .cursor_pointer()
            .hover(move |style| style.bg(rgb(theme.bg_hover)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _event, window, cx| {
                    this.host.dispatch(
                        PanelAction::Path(primary_action, primary_path.clone()),
                        window,
                        cx,
                    );
                    cx.stop_propagation();
                }),
            )
            .child(Self::render_lucide_icon(
                if matches!(state, TerminalGitPathState::Conflict) {
                    LucideIcon::AlertTriangle
                } else {
                    LucideIcon::FileCode
                },
                12.0,
                if matches!(state, TerminalGitPathState::Conflict) {
                    state.color(theme)
                } else {
                    rgb(theme.text_muted)
                },
            ))
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_none()
                            .max_w(relative(0.62))
                            .truncate()
                            .text_size(px(12.0))
                            .font_family(self.terminal_git_mono_font())
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .child(file_name),
                    )
                    .when_some(parent_path, |identity, parent_path| {
                        identity.child(
                            div()
                                .flex_1()
                                .min_w(px(0.0))
                                .truncate()
                                .text_size(px(11.0))
                                .font_family(self.terminal_git_mono_font())
                                .text_color(rgb(theme.text_muted))
                                .child(parent_path),
                        )
                    })
                    .when_some(original_path, |identity, original_path| {
                        identity.child(
                            div()
                                .flex_none()
                                .max_w(px(100.0))
                                .truncate()
                                .text_size(px(10.0))
                                .font_family(self.terminal_git_mono_font())
                                .text_color(rgb(theme.text_muted))
                                .child(format!("← {original_path}")),
                        )
                    }),
            )
            .child(self.render_terminal_git_path_state(state));

        let mut actions = div().flex().items_center().gap(px(2.0));
        for action in state.row_actions() {
            actions = actions.child(self.render_terminal_git_path_action_button(
                *action,
                path_value.clone(),
                cx,
            ));
        }
        row = row.child(actions);
        row.into_any_element()
    }

    fn render_terminal_git_path_state(&self, state: TerminalGitPathState) -> AnyElement {
        div()
            .w(px(18.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .font_family(self.terminal_git_mono_font())
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_size(px(self.tokens.metrics.ui_text_2xs))
            .text_color(state.color(self.tokens.ui))
            .child(self.i18n.t(state.label_key()))
            .into_any_element()
    }

    fn render_terminal_git_group_count(&self, count: u32, color: Rgba) -> AnyElement {
        div()
            .h(px(18.0))
            .min_w(px(18.0))
            .flex_none()
            .rounded(px(self.tokens.radii.sm))
            .px(px(5.0))
            .flex()
            .items_center()
            .justify_center()
            .font_family(self.terminal_git_mono_font())
            .text_size(px(10.0))
            .text_color(color)
            .bg(rgba((self.tokens.ui.bg_sunken << 8) | 0xb3))
            .child(count.to_string())
            .into_any_element()
    }

    pub(super) fn render_terminal_git_repository_icon_action_button(
        &self,
        action: TerminalGitRepositoryAction,
        scope_label: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let action_label = self
            .i18n
            .t(terminal_git_repository_action_label_key(action));
        let tooltip = format!("{action_label} · {scope_label}");
        self.workspace_tooltip_icon_button(
            terminal_git_action_icon(action),
            12.0,
            rgb(self.tokens.ui.text_muted),
            IconButtonOptions {
                idle_opacity: 0.78,
                hover_background: Some(rgb(self.tokens.ui.bg_hover)),
                ..IconButtonOptions::opaque_toolbar(22.0, ButtonRadius::Sm)
            },
            tooltip,
            "terminal-git-group-action",
            cx.listener(move |this, _event, window, cx| {
                this.host
                    .dispatch(PanelAction::Repository(action), window, cx);
                cx.stop_propagation();
            }),
            cx,
        )
    }

    fn render_terminal_git_path_action_button(
        &self,
        action: TerminalGitPathAction,
        path: String,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let action_label = self.i18n.t(terminal_git_path_action_label_key(action));
        let tooltip = format!("{action_label} · {path}");
        self.workspace_tooltip_icon_button(
            terminal_git_path_action_icon(action),
            12.0,
            rgb(self.tokens.ui.text_muted),
            IconButtonOptions {
                idle_opacity: 0.72,
                hover_background: Some(rgb(self.tokens.ui.bg_hover)),
                ..IconButtonOptions::opaque_toolbar(22.0, ButtonRadius::Sm)
            },
            tooltip,
            "terminal-git-path-action",
            cx.listener(move |this, _event, window, cx| {
                this.host
                    .dispatch(PanelAction::Path(action, path.clone()), window, cx);
                cx.stop_propagation();
            }),
            cx,
        )
    }
}
#[cfg(test)]
mod tests {
    use super::{GitChangedPath, TerminalGitPathGroup, TerminalGitPathState};

    #[test]
    fn worktree_group_preserves_modified_and_untracked_status() {
        let modified =
            GitChangedPath::from_parts("src/lib.rs", None::<String>, false, true, false, false)
                .expect("modified path");
        let untracked =
            GitChangedPath::from_parts("src/new.rs", None::<String>, false, false, true, false)
                .expect("untracked path");

        assert!(matches!(
            TerminalGitPathState::from_path(&modified, TerminalGitPathGroup::Worktree),
            TerminalGitPathState::Modified
        ));
        assert!(matches!(
            TerminalGitPathState::from_path(&untracked, TerminalGitPathGroup::Worktree),
            TerminalGitPathState::Untracked
        ));
    }
}
