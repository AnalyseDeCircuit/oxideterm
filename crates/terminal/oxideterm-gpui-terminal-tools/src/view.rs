// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

mod context;
mod git;
use crate::{TerminalTools, terminal_cwd, terminal_git::*};
use gpui::{prelude::*, *};
use oxideterm_environment::{
    CurrentDirectoryScope, GitBranchReference, GitChangedPath, GitProbeKey, GitRepositorySnapshot,
    GitRepositoryStatus, ProjectProbeKey, ProjectSnapshot, ProjectTask, ProjectTaskGroup,
};
use oxideterm_gpui_command_sender::{
    directory::{self, DirectoryAction, TERMINAL_CWD_MENU_MARGIN, terminal_cwd_browse_element_id},
    toolbar::TERMINAL_COMMAND_BAR_POPOVER_BOTTOM,
};
use oxideterm_gpui_ui::button::{ButtonRadius, IconButtonOptions};
use oxideterm_gpui_ui::context_menu::context_menu_pointer_event_boundary;
use oxideterm_gpui_ui::{
    ActionChipOptions, ActionChipTextTone, CommandPanelOptions, MonospaceDatumOptions,
    MonospaceDatumTone, StatusPillOptions, StatusTone, SurfacePadding, action_chip,
    action_chip_foreground, command_panel, command_panel_body, monospace_datum, status_pill,
};
use oxideterm_gpui_ui::{icons::LucideIcon, scroll::ScrollableElement};
use oxideterm_i18n::I18n;
use oxideterm_ssh::NodeId;
use oxideterm_theme::ThemeTokens;

const TERMINAL_GIT_BRANCH_MENU_WIDTH: f32 = 440.0;
const TERMINAL_GIT_BRANCH_MENU_BODY_MAX_HEIGHT: f32 = 360.0;
const TERMINAL_GIT_BRANCH_MENU_MARGIN: f32 = 12.0;
const TERMINAL_PROJECT_MENU_WIDTH: f32 = 500.0;
const TERMINAL_PROJECT_MENU_BODY_MAX_HEIGHT: f32 = 360.0;
const TERMINAL_PROJECT_MENU_MARGIN: f32 = 12.0;

#[derive(Clone, Copy)]
pub enum PanelKind {
    Git,
    Directory,
    Project,
}
#[derive(Clone, Copy)]
pub enum PanelInput {
    Branch,
    Commit,
    Directory,
    Project,
}
pub enum PanelAction {
    Repository(TerminalGitRepositoryAction),
    Path(TerminalGitPathAction, String),
    Commit,
    Suggest,
    Branch(GitBranchReference),
    Checkout,
    Rebase,
    Create,
    Rename,
    Track,
    Copy(String),
    OpenLocal(String),
    OpenSftp(NodeId, String),
    OpenIde(NodeId, String),
    InsertPath(String),
    Switch(String, bool),
    Run(ProjectTask),
    InsertTask(ProjectTask),
}
pub struct PanelButton {
    pub icon: LucideIcon,
    pub size: f32,
    pub color: Rgba,
    pub options: IconButtonOptions,
    pub label: String,
    pub id: &'static str,
    pub listener: Box<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>,
}
pub trait PanelHost {
    fn dispatch(&self, action: PanelAction, window: &mut Window, cx: &mut App);
    fn input(&self, input: PanelInput, cx: &mut App) -> AnyElement;
    fn button(&self, button: PanelButton, cx: &App) -> AnyElement;
    fn hint(&self, id: &str, content: Option<(String, f32, f32)>, cx: &mut App);
}

#[derive(IntoElement)]
pub struct ToolPanel {
    pub kind: PanelKind,
    pub terminal: Entity<TerminalTools>,
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub mono_font: SharedString,
    pub git_key: Option<GitProbeKey>,
    pub project_key: Option<ProjectProbeKey>,
    pub current_path: Option<String>,
    pub allow_sftp: bool,
    pub allow_ide: bool,
    pub anchor: Option<Bounds<Pixels>>,
    pub bar: Option<Bounds<Pixels>>,
    pub host: Box<dyn PanelHost>,
}

pub(crate) fn panel_list_state(len: usize) -> ListState {
    oxideterm_gpui_ui::virtual_list::tauri_virtual_list_state(
        len,
        ListAlignment::Top,
        directory::list_spec(),
    )
}
struct PanelView {
    paths: std::cell::RefCell<Option<git::PathRows>>,
    panel: ToolPanel,
    _changes: Subscription,
}

impl RenderOnce for ToolPanel {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = match self.kind {
            PanelKind::Git => "git",
            PanelKind::Directory => "directory",
            PanelKind::Project => "project",
        };
        let key = (id, self.terminal.entity_id().as_u64());
        // Unlike use_keyed_state, element state doesn't forward every hover or list
        // update to the parent workspace. The uncached view draws the new frame below.
        window.with_global_id(key.into(), |id, window| {
            window.with_element_state(id, |previous: Option<Entity<PanelView>>, _| {
                let view = if let Some(view) = previous {
                    view.update(cx, |view, _| view.panel = self);
                    view
                } else {
                    cx.new(|cx| PanelView {
                        _changes: cx.observe(&self.terminal, |_, _, cx| cx.notify()),
                        paths: Default::default(),
                        panel: self,
                    })
                };
                (view.clone(), view)
            })
        })
    }
}
impl std::ops::Deref for PanelView {
    type Target = ToolPanel;
    fn deref(&self) -> &Self::Target {
        &self.panel
    }
}
impl Render for PanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        match self.kind {
            PanelKind::Git => self.render_terminal_git_branch_picker(cx),
            PanelKind::Directory => self.render_terminal_cwd_picker(cx),
            PanelKind::Project => self.render_terminal_project_panel(cx),
        }
    }
}

impl PanelView {
    fn left(&self) -> f32 {
        let (width, margin) = match self.kind {
            PanelKind::Git => (
                TERMINAL_GIT_BRANCH_MENU_WIDTH,
                TERMINAL_GIT_BRANCH_MENU_MARGIN,
            ),
            PanelKind::Project => (TERMINAL_PROJECT_MENU_WIDTH, TERMINAL_PROJECT_MENU_MARGIN),
            PanelKind::Directory => {
                return match (self.anchor, self.bar) {
                    (Some(chip), Some(bar)) => directory::picker_left(chip, bar),
                    _ => TERMINAL_CWD_MENU_MARGIN,
                };
            }
        };
        let (Some(chip), Some(bar)) = (self.anchor, self.bar) else {
            return margin;
        };
        let desired = f32::from(chip.left() - bar.left());
        desired.clamp(
            margin,
            (f32::from(bar.size.width) - width - margin).max(margin),
        )
    }
    fn active_terminal_git_snapshot(
        &self,
        cx: &App,
    ) -> Option<std::sync::Arc<GitRepositorySnapshot>> {
        self.terminal.read(cx).git_snapshot(self.git_key.as_ref()?)
    }
    fn active_terminal_project_snapshot(
        &self,
        cx: &App,
    ) -> Option<std::sync::Arc<ProjectSnapshot>> {
        self.terminal
            .read(cx)
            .project_snapshot(self.project_key.as_ref()?)
    }
    fn workspace_tooltip_icon_button(
        &self,
        icon: LucideIcon,
        size: f32,
        color: Rgba,
        options: IconButtonOptions,
        label: String,
        id: &'static str,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        cx: &App,
    ) -> AnyElement {
        self.host.button(
            PanelButton {
                icon,
                size,
                color,
                options,
                label,
                id,
                listener: Box::new(listener),
            },
            cx,
        )
    }
    fn queue_workspace_tooltip(&self, id: String, label: String, x: f32, y: f32, cx: &mut App) {
        self.host.hint(&id, Some((label, x, y)), cx)
    }
    fn clear_workspace_tooltip(&self, id: &str, cx: &mut App) {
        self.host.hint(id, None, cx)
    }
    fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
        svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }
    fn render_loading_icon(&self, id: &'static str, size: f32, color: Rgba) -> AnyElement {
        oxideterm_gpui_ui::motion::animated_spinner(
            &self.tokens,
            id,
            svg()
                .path(LucideIcon::LoaderCircle.path())
                .size(px(size))
                .text_color(color),
        )
    }
    fn ai_stream_error_text(&self, error: &str) -> Option<String> {
        let text = self.i18n.t(oxideterm_ai::stream_error_label(error)?);
        Some(match oxideterm_ai::stream_error_http_status(error) {
            Some(status) => format!("{text} (HTTP {status})"),
            None => text,
        })
    }
}
fn terminal_git_section_icon(section: TerminalGitPanelSection) -> LucideIcon {
    match section {
        TerminalGitPanelSection::Branches => LucideIcon::GitFork,
        TerminalGitPanelSection::Changes => LucideIcon::Pencil,
        TerminalGitPanelSection::Resolve => LucideIcon::AlertTriangle,
        TerminalGitPanelSection::More => LucideIcon::MoreVertical,
    }
}

fn terminal_git_action_icon(action: TerminalGitRepositoryAction) -> LucideIcon {
    match action {
        TerminalGitRepositoryAction::Fetch => LucideIcon::RefreshCw,
        TerminalGitRepositoryAction::FetchAll => LucideIcon::RefreshCw,
        TerminalGitRepositoryAction::Pull => LucideIcon::Download,
        TerminalGitRepositoryAction::Push
        | TerminalGitRepositoryAction::Publish
        | TerminalGitRepositoryAction::PushTags => LucideIcon::Upload,
        TerminalGitRepositoryAction::Status => LucideIcon::ListChecks,
        TerminalGitRepositoryAction::Diff | TerminalGitRepositoryAction::DiffStaged => {
            LucideIcon::FileText
        }
        TerminalGitRepositoryAction::Log
        | TerminalGitRepositoryAction::LogStat
        | TerminalGitRepositoryAction::Reflog => LucideIcon::History,
        TerminalGitRepositoryAction::Stash => LucideIcon::Archive,
        TerminalGitRepositoryAction::StashList => LucideIcon::ListTree,
        TerminalGitRepositoryAction::StashPop => LucideIcon::Inbox,
        TerminalGitRepositoryAction::StashShowLatest => LucideIcon::FileText,
        TerminalGitRepositoryAction::StashApplyLatest => LucideIcon::Inbox,
        TerminalGitRepositoryAction::StashDropLatest => LucideIcon::Trash2,
        TerminalGitRepositoryAction::StageAll => LucideIcon::Plus,
        TerminalGitRepositoryAction::UnstageAll => LucideIcon::RotateCcw,
        TerminalGitRepositoryAction::Commit
        | TerminalGitRepositoryAction::CommitVerbose
        | TerminalGitRepositoryAction::CommitSignoff => LucideIcon::CheckCircle,
        TerminalGitRepositoryAction::Amend | TerminalGitRepositoryAction::AmendNoEdit => {
            LucideIcon::Pencil
        }
        TerminalGitRepositoryAction::RebasePull
        | TerminalGitRepositoryAction::RebaseInteractive => LucideIcon::GitFork,
        TerminalGitRepositoryAction::BranchVerbose => LucideIcon::GitFork,
        TerminalGitRepositoryAction::RemoteList => LucideIcon::Network,
        TerminalGitRepositoryAction::TagList => LucideIcon::Hash,
        TerminalGitRepositoryAction::WorktreeList => LucideIcon::FolderOpen,
        TerminalGitRepositoryAction::ConflictFiles => LucideIcon::AlertTriangle,
        TerminalGitRepositoryAction::Continue(_) => LucideIcon::Check,
        TerminalGitRepositoryAction::Abort(_) => LucideIcon::X,
        TerminalGitRepositoryAction::Skip(_) => LucideIcon::ArrowRight,
    }
}

fn terminal_project_group_icon(group: ProjectTaskGroup) -> LucideIcon {
    match group {
        ProjectTaskGroup::Develop => LucideIcon::Rocket,
        ProjectTaskGroup::Test => LucideIcon::CheckCircle,
        ProjectTaskGroup::Build => LucideIcon::FileCode,
        ProjectTaskGroup::Run => LucideIcon::Play,
        ProjectTaskGroup::Docker => LucideIcon::HardDrive,
        ProjectTaskGroup::Custom => LucideIcon::ListChecks,
    }
}

fn terminal_project_group_label_key(group: ProjectTaskGroup) -> &'static str {
    match group {
        ProjectTaskGroup::Develop => "terminal.project.group_develop",
        ProjectTaskGroup::Test => "terminal.project.group_test",
        ProjectTaskGroup::Build => "terminal.project.group_build",
        ProjectTaskGroup::Run => "terminal.project.group_run",
        ProjectTaskGroup::Docker => "terminal.project.group_docker",
        ProjectTaskGroup::Custom => "terminal.project.group_custom",
    }
}
