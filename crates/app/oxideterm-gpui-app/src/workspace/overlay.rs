// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use gpui::{Task, WeakEntity};
use oxideterm_gpui_settings_view::{SettingsSelectAnchorExt, settings_slider_anchor_id};
use oxideterm_gpui_shell::overlays::transients::*;
use oxideterm_gpui_ui::select::{OverlayAnchor, SelectAnchorId};

mod ssh_diagnostic;

impl WorkspaceApp {
    pub(in crate::workspace) fn update_settings_select_anchor(
        &mut self,
        window_id: gpui::WindowId,
        anchor: OverlayAnchor,
        cx: &mut Context<Self>,
    ) {
        let is_open_select_in_other_window = self
            .open_settings_select
            .is_some_and(|select| select.anchor_id() == anchor.id)
            && self.open_settings_select_owner_window_id != Some(window_id);
        self.settings_select_anchors
            .insert((window_id, anchor.id), anchor);
        if is_open_select_in_other_window {
            // The popup is mounted in the owning native window. Ignore a
            // coincidental repaint from another window instead of replacing
            // its coordinate space with foreign bounds.
            return;
        }
        self.update_select_anchor(anchor, cx);
    }

    pub(in crate::workspace) fn update_select_anchor(
        &mut self,
        anchor: OverlayAnchor,
        cx: &mut Context<Self>,
    ) {
        // Resolve new-connection anchors through their canonical mapping so a
        // newly added select cannot silently lose its root-mounted overlay.
        let should_notify = self
            .open_settings_select
            .is_some_and(|select| select.anchor_id() == anchor.id)
            || self
                .connection_form_state(cx)
                .open_select
                .is_some_and(|select| Self::new_connection_select_anchor_id(select) == anchor.id)
            || matches!(
                (self.cloud_sync.read(cx).view.open_select, anchor.id),
                (
                    Some(crate::workspace::cloud_sync::CloudSyncSelect::Backend),
                    SelectAnchorId::CloudSyncBackend
                ) | (
                    Some(crate::workspace::cloud_sync::CloudSyncSelect::AuthMode),
                    SelectAnchorId::CloudSyncAuthMode
                ) | (
                    Some(crate::workspace::cloud_sync::CloudSyncSelect::ConflictStrategy),
                    SelectAnchorId::CloudSyncConflictStrategy
                )
            )
            || (matches!(
                anchor.id,
                SelectAnchorId::AiPanelRoot
                    | SelectAnchorId::AiConversationList
                    | SelectAnchorId::AiChatMenu
                    | SelectAnchorId::AiModelSelector
                    | SelectAnchorId::AiInlineModelSelector
                    | SelectAnchorId::AiReasoningMenu
                    | SelectAnchorId::AiSafetyMenu
                    | SelectAnchorId::AiContextPopover
                    | SelectAnchorId::AiAutocomplete
            ) && self.has_ai_sidebar_floating_overlay(cx))
            || (anchor.id == SelectAnchorId::TerminalBroadcastMenu
                && self.terminal.read(cx).broadcast.broadcast_menu_open())
            || (anchor.id == SelectAnchorId::TerminalCommandBar
                && self.terminal.read(cx).quick_commands.is_open())
            || (anchor.id == SelectAnchorId::TerminalCwdMenu
                && self.terminal_tools.read(cx).cwd_picker_open())
            || (anchor.id == SelectAnchorId::TerminalGitBranchMenu
                && self.terminal_tools.read(cx).git_panel_open())
            || (anchor.id == SelectAnchorId::TerminalProjectMenu
                && self.terminal_tools.read(cx).project_panel_open())
            || (anchor.id == SelectAnchorId::SessionManagerViewMode
                && self
                    .connections
                    .session_manager
                    .read(cx)
                    .view_mode_menu_open)
            || (anchor.id == SelectAnchorId::ActiveSessionSort && self.session_sort_menu_open)
            || (anchor.id == SelectAnchorId::TitlebarTabScope
                && self.command_palette.read(cx).is_open()
                && self.command_palette.read(cx).content()
                    == oxideterm_gpui_shell::palette::PaletteContent::TabScopes)
            || (anchor.id == SelectAnchorId::SessionManagerSort
                && self.connections.session_manager.read(cx).sort_menu_open)
            || (anchor.id == SelectAnchorId::SessionManagerBatchMove
                && self.connections.session_manager.read(cx).show_batch_move)
            || (anchor.id == SelectAnchorId::SessionManagerBatchTemplate
                && self
                    .connections
                    .session_manager
                    .read(cx)
                    .batch_add
                    .as_ref()
                    .is_some_and(|dialog| dialog.template_menu_open))
            || (anchor.id == SelectAnchorId::SessionManagerBatchKeyAuth && {
                // The key menu only owns a trigger while it is open; a
                // closed menu must not claim the anchor.
                let session_manager = self.connections.session_manager.read(cx);
                session_manager.batch_add_uses_key_auth()
                    && session_manager
                        .batch_add
                        .as_ref()
                        .is_some_and(|dialog| dialog.key_menu_open)
            })
            || self
                .settings_workspace
                .read(cx)
                .slider_drag()
                .is_some_and(|slider| settings_slider_anchor_id(slider) == anchor.id);
        if !should_notify && !select_anchor_tracks_while_closed(anchor.id) {
            self.select_anchors.remove(&anchor.id);
            return;
        }
        if self.select_anchors.get(&anchor.id) != Some(&anchor) {
            self.select_anchors.insert(anchor.id, anchor);
            if should_notify {
                cx.notify();
            }
        }
    }
}

pub(in crate::workspace) fn select_anchor_tracks_while_closed(anchor_id: SelectAnchorId) -> bool {
    // Browser/Radix selects can synchronously read their trigger rect on the
    // opening click. GPUI portals cannot, so modal select triggers keep a
    // closed-state anchor cache without notifying; that makes first-click open
    // immediate while scroll handlers still clear stale coordinates.
    if anchor_id.is_settings_select_trigger()
        || anchor_id.is_new_connection_select_trigger()
        || anchor_id.is_cloud_sync_select_trigger()
    {
        return true;
    }

    // Sliders and non-settings overlays also need an anchor before pointer-down
    // can open or drag them.
    matches!(
        anchor_id,
        SelectAnchorId::ActiveSessionSort
            | SelectAnchorId::TitlebarTabScope
            | SelectAnchorId::SettingsAppearanceUiFontSizeSlider
            | SelectAnchorId::SettingsAppearanceBorderRadiusSlider
            | SelectAnchorId::OnboardingBorderRadiusSlider
            | SelectAnchorId::SettingsAppearanceWindowOpacitySlider
            | SelectAnchorId::SettingsAppearanceFrostedGlassOpacitySlider
            | SelectAnchorId::SettingsAppearanceFrostedGlassBlurStrengthSlider
            | SelectAnchorId::SettingsAppearanceBackgroundOpacitySlider
            | SelectAnchorId::SettingsAppearanceBackgroundBlurSlider
            | SelectAnchorId::SettingsBackgroundSurfaceOpacity
            | SelectAnchorId::SettingsBackgroundReadability
            | SelectAnchorId::SettingsBackgroundEffectStrength
            | SelectAnchorId::SettingsBackgroundEffectSheen
            | SelectAnchorId::SettingsBackgroundEffectSpeed
            | SelectAnchorId::SettingsBackgroundEffectSize
            | SelectAnchorId::SettingsBackgroundEffectBrightness
            | SelectAnchorId::SettingsBackgroundEffectRoughness
            | SelectAnchorId::SettingsBackgroundEffectDirection
            | SelectAnchorId::SettingsBackgroundParticleCount
            | SelectAnchorId::SettingsBackgroundCameraAmount
            | SelectAnchorId::SettingsBackgroundCameraSpeed
            | SelectAnchorId::SettingsTerminalFontSizeSlider
            | SelectAnchorId::AiPanelRoot
            | SelectAnchorId::AiConversationList
            | SelectAnchorId::AiChatMenu
            | SelectAnchorId::AiModelSelector
            | SelectAnchorId::AiInlineModelSelector
            | SelectAnchorId::AiReasoningMenu
            | SelectAnchorId::AiSafetyMenu
            | SelectAnchorId::AiContextPopover
            | SelectAnchorId::AiAutocomplete
            | SelectAnchorId::NewConnectionGroup
            | SelectAnchorId::NewConnectionKeyAuthSource
            | SelectAnchorId::NewConnectionManagedKey
            | SelectAnchorId::NewConnectionLoginCredential
            | SelectAnchorId::NewConnectionJumpLoginCredential
            | SelectAnchorId::NewConnectionSecondaryLoginCredential
            | SelectAnchorId::NewConnectionTotp
            | SelectAnchorId::NewConnectionJumpTotp
            | SelectAnchorId::NewConnectionJumpSavedConnection
            | SelectAnchorId::NewConnectionRemoteDesktopSshGateway
            | SelectAnchorId::NewConnectionJumpKeyAuthSource
            | SelectAnchorId::NewConnectionJumpManagedKey
            | SelectAnchorId::NewConnectionSerialPort
            | SelectAnchorId::NewConnectionSerialDataBits
            | SelectAnchorId::NewConnectionSerialStopBits
            | SelectAnchorId::NewConnectionSerialParity
            | SelectAnchorId::NewConnectionSerialFlowControl
            | SelectAnchorId::IdeAgentStatus
            // Broadcast targets are rendered through the root backdrop, but
            // Tauri/Radix positions them from the trigger button. Keep the
            // closed trigger rect warm so the first pointer-down opens at the
            // command-bar/tabbar button even when the AI sidebar changes root width.
            | SelectAnchorId::TerminalBroadcastMenu
            // Quick Commands uses Tauri's `min(860px, calc(100% - 1.5rem))`
            // width against the command bar. Keep the bar rect warm so the
            // first open and later resizes can compute the same adaptive width.
            | SelectAnchorId::TerminalCommandBar
            | SelectAnchorId::TerminalCwdMenu
            | SelectAnchorId::TerminalGitBranchMenu
            | SelectAnchorId::TerminalProjectMenu
            | SelectAnchorId::TerminalCastSeekbar
            | SelectAnchorId::RemoteDesktopResizeMenu(_)
            | SelectAnchorId::RemoteDesktopSpiceUsbMenu(_)
            | SelectAnchorId::RemoteDesktopSpiceDisplayMenu(_)
            // Session Manager toolbar menus use window-anchored overlays, so
            // their trigger bounds must be cached before pointer-down.
            | SelectAnchorId::SessionManagerViewMode
            | SelectAnchorId::SessionManagerSort
            | SelectAnchorId::SessionManagerSidebarSort
            | SelectAnchorId::SessionManagerBatchMove
    )
}

const WORKSPACE_NOTICE_TTL: Duration = Duration::from_secs(4);
const PLUGIN_REQUIRED_NOTICE_TTL: Duration = Duration::from_secs(12);

use oxideterm_gpui_connections::progress::{
    ActiveConnectionCard, ConnectionCards, diagnostic_detail_surface,
};
#[cfg(test)]
pub(super) use oxideterm_gpui_connections::progress::{
    CONNECTION_TRACE_SUCCESS_TTL, CONNECTION_TRACE_UPDATE_COALESCE,
    coalesce_connection_trace_running_events,
};
const TERMINAL_FONT_SIZE_HUD_HORIZONTAL_PADDING: f32 = 20.0;
const TERMINAL_FONT_SIZE_HUD_VERTICAL_PADDING: f32 = 12.0;
const TERMINAL_FONT_SIZE_HUD_VALUE_TEXT_SIZE: f32 = 24.0;
const TERMINAL_FONT_SIZE_HUD_UNIT_TEXT_SIZE: f32 = 16.0;
const TERMINAL_FONT_SIZE_HUD_UNIT_GAP: f32 = 2.0;
const TERMINAL_FONT_SIZE_HUD_BACKGROUND_ALPHA: u32 = 0xe6;

/// Typed cross-system updates accepted by the window overlay owner.
pub(in crate::workspace) enum WorkspaceOverlayIntent {
    Notice {
        notice: TerminalNotice,
        ttl: Duration,
    },
    PluginRequired {
        notice: TerminalNotice,
        plugin_id: String,
        label: String,
        workspace: WeakEntity<WorkspaceApp>,
    },
    ShellIntegrationReady {
        notice: TerminalNotice,
        node_id: NodeId,
        label: String,
        workspace: WeakEntity<WorkspaceApp>,
    },
    AppearanceSetup {
        notice: TerminalNotice,
        scheme: Option<bool>,
        label: String,
        workspace: WeakEntity<WorkspaceApp>,
    },
    PluginProgress {
        key: String,
        notice: TerminalNotice,
        ttl: Duration,
    },
    DismissPluginProgress {
        key: String,
    },
    ConnectionTraceEvents(Vec<ConnectionTraceEvent>),
    QueueTooltip {
        id: String,
        label: String,
        x: f32,
        y: f32,
    },
    ClearTooltip {
        id: String,
    },
    SuppressTooltip {
        id: String,
    },
    SuppressActiveTooltip,
    ClearAllTooltips,
    ShowZenHint {
        ttl: Duration,
        label: String,
    },
    ClearZenHint,
    ShowTerminalFontSizeHud {
        font_size: i64,
        ttl: Duration,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::workspace) enum WorkspaceOverlayConfirmKind {
    SettingsReset,
    CommandHistoryClear {
        all: bool,
    },
    LegalNotice,
    ThirdPartyNotices,
    NativeUpdateReleaseNotes,
    NodeDisconnect {
        node_id: NodeId,
        display_name: Arc<str>,
        remove_after_disconnect: bool,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::workspace) struct WorkspaceOverlayConfirmSnapshot {
    pub(in crate::workspace) kind: WorkspaceOverlayConfirmKind,
    pub(in crate::workspace) phase: oxideterm_gpui_ui::motion::ExitPhase,
    pub(in crate::workspace) focused_action: Option<ConfirmDialogAction>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::workspace) enum WorkspaceOverlayConfirmEffect {
    ResetSettings,
    ClearCommandHistory {
        all: bool,
    },
    DisconnectNode {
        node_id: NodeId,
        remove_after_disconnect: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::workspace) enum WorkspaceOverlayConfirmKeyAction {
    Cancel,
    Confirm,
    Handled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::workspace) enum WorkspaceOverlayConfirmOwnerKind {
    SettingsReset,
    CommandHistoryClear,
    LegalNotice,
    NativeUpdateReleaseNotes,
    NodeDisconnect,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::workspace) struct WorkspaceOverlayConfirmOwnerSnapshot {
    pub(in crate::workspace) kind: WorkspaceOverlayConfirmOwnerKind,
    pub(in crate::workspace) phase: oxideterm_gpui_ui::motion::ExitPhase,
}

#[derive(Clone, Debug)]
struct NoticeAction {
    target: NoticeActionTarget,
    label: String,
    workspace: WeakEntity<WorkspaceApp>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum NoticeActionTarget {
    Plugin(String),
    SshTerminal(NodeId),
    AppearanceSettings(Option<bool>),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TerminalFontSizeHud {
    font_size: i64,
    generation: u64,
    expires_at: Instant,
}

struct ZenHint {
    label: String,
    expires_at: Instant,
}

/// Owns every window-global transient overlay and its delivery/timer lifetime.
pub(in crate::workspace) struct WorkspaceOverlayEntity {
    notice_tx: ToastInbox<TerminalNotice>,
    _notice_wake: delivery::ActiveDeliveryWake,
    _notice_delivery_task: Task<()>,
    deadline_task: Option<Task<()>>,
    armed_deadline: Option<Instant>,
    deadline_generation: u64,
    transients: TransientOverlays<TerminalNotice, NoticeAction>,
    progress: ConnectionCards,
    zen_hint: Option<ZenHint>,
    terminal_font_size_hud: Option<TerminalFontSizeHud>,
    terminal_font_size_hud_generation: u64,
    confirm: Option<WorkspaceOverlayConfirmKind>,
    confirm_presence: oxideterm_gpui_ui::motion::ExitPresence,
    confirm_focused_action: Option<ConfirmDialogAction>,
    confirm_exit_task: Option<Task<()>>,
}

impl WorkspaceOverlayEntity {
    pub(in crate::workspace) fn new(
        control_exit_duration: Duration,
        cx: &mut Context<Self>,
    ) -> Self {
        let notice_wake = delivery::ActiveDeliveryWake::default();
        let notice_tx = ToastInbox::new(
            notice_wake.clone(),
            |notice| {
                let notice = clean_notice(notice);
                log_ui_notice(&notice, "notice_channel");
                notice
            },
            important_notice,
            |a, b| {
                a.variant == b.variant
                    && a.title == b.title
                    && a.description == b.description
                    && a.progress == b.progress
                    && a.status_text == b.status_text
            },
        );
        let release_wake = notice_wake.clone();
        cx.on_release(move |_, _| {
            // Background producers may outlive the window overlay Entity.
            release_wake.stop();
        })
        .detach();
        let delivery_wake = notice_wake.clone();
        let notice_delivery_task = cx.spawn(async move |overlay, cx| {
            loop {
                delivery_wake.wait().await;
                let should_drain = delivery_wake.take();
                let stopped = delivery_wake.is_stopped();
                if should_drain {
                    let backlog_remaining = overlay
                        .update(cx, |overlay, cx| overlay.drain_notices(cx))
                        .unwrap_or(false);
                    if backlog_remaining {
                        delivery_wake.mark();
                    }
                }
                if stopped {
                    break;
                }
            }
        });
        Self {
            notice_tx,
            _notice_wake: notice_wake,
            _notice_delivery_task: notice_delivery_task,
            deadline_task: None,
            armed_deadline: None,
            deadline_generation: 0,
            transients: TransientOverlays::new(control_exit_duration),
            progress: ConnectionCards::default(),
            zen_hint: None,
            terminal_font_size_hud: None,

            terminal_font_size_hud_generation: 0,
            confirm: None,
            confirm_presence: oxideterm_gpui_ui::motion::ExitPresence::visible(),
            confirm_focused_action: None,
            confirm_exit_task: None,
        }
    }

    pub(in crate::workspace) fn notice_sender(&self) -> ToastInbox<TerminalNotice> {
        self.notice_tx.clone()
    }

    pub(in crate::workspace) fn apply_intent(
        &mut self,
        intent: WorkspaceOverlayIntent,
        cx: &mut Context<Self>,
    ) -> bool {
        let changed = match intent {
            WorkspaceOverlayIntent::Notice { notice, ttl } => {
                let notice = clean_notice(notice);
                log_ui_notice(&notice, "intent_notice");
                let important = important_notice(&notice);
                self.transients.push_prioritized(
                    notice,
                    ttl,
                    None,
                    cx.background_executor().now(),
                    important,
                );
                true
            }
            WorkspaceOverlayIntent::PluginRequired {
                notice,
                plugin_id,
                label,
                workspace,
            } => {
                let notice = clean_notice(notice);
                log_ui_notice(&notice, "plugin_required");
                self.transients.push_notice(
                    notice,
                    PLUGIN_REQUIRED_NOTICE_TTL,
                    Some(NoticeAction {
                        target: NoticeActionTarget::Plugin(plugin_id),
                        label,
                        workspace,
                    }),
                    cx.background_executor().now(),
                );
                true
            }
            WorkspaceOverlayIntent::ShellIntegrationReady {
                notice,
                node_id,
                label,
                workspace,
            } => {
                let notice = clean_notice(notice);
                log_ui_notice(&notice, "shell_integration");
                self.transients.push_notice(
                    notice,
                    Duration::from_secs(12),
                    Some(NoticeAction {
                        target: NoticeActionTarget::SshTerminal(node_id),
                        label,
                        workspace,
                    }),
                    cx.background_executor().now(),
                );
                true
            }
            WorkspaceOverlayIntent::AppearanceSetup {
                notice,
                scheme,
                label,
                workspace,
            } => {
                let notice = clean_notice(notice);
                log_ui_notice(&notice, "appearance_setup");
                self.transients.push_notice(
                    notice,
                    Duration::from_secs(12),
                    Some(NoticeAction {
                        target: NoticeActionTarget::AppearanceSettings(scheme),
                        label,
                        workspace,
                    }),
                    cx.background_executor().now(),
                );
                true
            }
            WorkspaceOverlayIntent::PluginProgress { key, notice, ttl } => {
                let notice = clean_notice(notice);
                if matches!(
                    notice.variant,
                    TerminalNoticeVariant::Error | TerminalNoticeVariant::Warning
                ) {
                    log_ui_notice(&notice, "plugin_progress");
                }
                self.transients.upsert_plugin_progress(
                    key,
                    notice,
                    ttl,
                    cx.background_executor().now(),
                );
                true
            }
            WorkspaceOverlayIntent::DismissPluginProgress { key } => self
                .transients
                .dismiss_plugin_progress(&key, cx.background_executor().now()),
            WorkspaceOverlayIntent::ConnectionTraceEvents(events) => {
                self.apply_connection_trace_events(events, cx.background_executor().now())
            }
            WorkspaceOverlayIntent::QueueTooltip { id, label, x, y } => self
                .transients
                .queue_tooltip(id, label, x, y, cx.background_executor().now()),
            WorkspaceOverlayIntent::ClearTooltip { id } => self
                .transients
                .clear_tooltip(&id, cx.background_executor().now()),
            WorkspaceOverlayIntent::SuppressTooltip { id } => self.transients.suppress_tooltip(id),
            WorkspaceOverlayIntent::SuppressActiveTooltip => {
                self.transients.suppress_active_tooltip()
            }
            WorkspaceOverlayIntent::ClearAllTooltips => self.transients.clear_all_tooltips(),
            WorkspaceOverlayIntent::ShowZenHint { ttl, label } => {
                self.zen_hint = Some(ZenHint {
                    label,
                    expires_at: cx.background_executor().now() + ttl,
                });
                true
            }
            WorkspaceOverlayIntent::ClearZenHint => self.zen_hint.take().is_some(),
            WorkspaceOverlayIntent::ShowTerminalFontSizeHud { font_size, ttl } => {
                self.terminal_font_size_hud_generation =
                    self.terminal_font_size_hud_generation.wrapping_add(1);
                self.terminal_font_size_hud = Some(TerminalFontSizeHud {
                    font_size,
                    generation: self.terminal_font_size_hud_generation,
                    expires_at: cx.background_executor().now() + ttl,
                });
                true
            }
        };
        if changed {
            self.schedule_next_deadline(cx);
            cx.notify();
        }
        changed
    }

    pub(in crate::workspace) fn set_control_exit_duration(
        &mut self,
        duration: Duration,
        cx: &mut Context<Self>,
    ) {
        if self.transients.control_exit_duration != duration {
            if self.transients.set_exit_duration(duration) {
                cx.notify();
            }
            self.schedule_next_deadline(cx);
        }
    }

    pub(in crate::workspace) fn open_confirm(
        &mut self,
        confirm: WorkspaceOverlayConfirmKind,
        cx: &mut Context<Self>,
    ) {
        // Window-global confirms are mutually exclusive; replacement cancels
        // the stale retained exit before installing the new payload.
        self.confirm_exit_task = None;
        self.confirm = Some(confirm);
        self.confirm_presence.reopen();
        self.confirm_focused_action = None;
        cx.notify();
    }

    pub(in crate::workspace) fn confirm_snapshot(&self) -> Option<WorkspaceOverlayConfirmSnapshot> {
        self.confirm
            .as_ref()
            .cloned()
            .map(|kind| WorkspaceOverlayConfirmSnapshot {
                kind,
                phase: self.confirm_presence.phase(),
                focused_action: self.confirm_focused_action,
            })
    }

    pub(in crate::workspace) fn confirm_owner_snapshot(
        &self,
    ) -> Option<WorkspaceOverlayConfirmOwnerSnapshot> {
        self.confirm
            .as_ref()
            .map(|confirm| WorkspaceOverlayConfirmOwnerSnapshot {
                kind: match confirm {
                    WorkspaceOverlayConfirmKind::CommandHistoryClear { .. } => {
                        WorkspaceOverlayConfirmOwnerKind::CommandHistoryClear
                    }
                    WorkspaceOverlayConfirmKind::SettingsReset => {
                        WorkspaceOverlayConfirmOwnerKind::SettingsReset
                    }
                    WorkspaceOverlayConfirmKind::LegalNotice
                    | WorkspaceOverlayConfirmKind::ThirdPartyNotices => {
                        WorkspaceOverlayConfirmOwnerKind::LegalNotice
                    }
                    WorkspaceOverlayConfirmKind::NativeUpdateReleaseNotes => {
                        WorkspaceOverlayConfirmOwnerKind::NativeUpdateReleaseNotes
                    }
                    WorkspaceOverlayConfirmKind::NodeDisconnect { .. } => {
                        WorkspaceOverlayConfirmOwnerKind::NodeDisconnect
                    }
                },
                phase: self.confirm_presence.phase(),
            })
    }

    pub(in crate::workspace) fn handle_confirm_key(
        &mut self,
        key: &str,
        shift: bool,
        blocked_by_primary_modifier: bool,
        cx: &mut Context<Self>,
    ) -> Option<WorkspaceOverlayConfirmKeyAction> {
        let confirm = self.confirm.as_ref()?;
        if blocked_by_primary_modifier
            || self.confirm_presence.phase() != oxideterm_gpui_ui::motion::ExitPhase::Visible
        {
            return None;
        }
        const FULL_ACTIONS: [ConfirmDialogAction; 2] =
            [ConfirmDialogAction::Cancel, ConfirmDialogAction::Confirm];
        const CLOSE_ACTION: [ConfirmDialogAction; 1] = [ConfirmDialogAction::Cancel];
        let actions = if matches!(
            confirm,
            WorkspaceOverlayConfirmKind::SettingsReset
                | WorkspaceOverlayConfirmKind::CommandHistoryClear { .. }
                | WorkspaceOverlayConfirmKind::NodeDisconnect { .. }
        ) {
            &FULL_ACTIONS[..]
        } else {
            &CLOSE_ACTION[..]
        };
        match browser_behavior::modal_footer_key_action(
            key,
            shift,
            actions,
            self.confirm_focused_action,
            ConfirmDialogAction::Cancel,
        ) {
            Some(browser_behavior::ModalFooterKeyAction::Cancel) => {
                self.confirm_focused_action = None;
                Some(WorkspaceOverlayConfirmKeyAction::Cancel)
            }
            Some(browser_behavior::ModalFooterKeyAction::Focus(action)) => {
                self.confirm_focused_action = Some(action);
                cx.notify();
                Some(WorkspaceOverlayConfirmKeyAction::Handled)
            }
            Some(browser_behavior::ModalFooterKeyAction::Activate(action)) => {
                self.confirm_focused_action = None;
                Some(match action {
                    ConfirmDialogAction::Cancel => WorkspaceOverlayConfirmKeyAction::Cancel,
                    ConfirmDialogAction::Confirm => WorkspaceOverlayConfirmKeyAction::Confirm,
                })
            }
            None => None,
        }
    }

    pub(in crate::workspace) fn begin_confirm_exit(
        &mut self,
        confirmed: bool,
        delay: Duration,
        cx: &mut Context<Self>,
    ) -> (bool, Option<WorkspaceOverlayConfirmEffect>) {
        let Some(confirm) = self.confirm.as_ref() else {
            return (false, None);
        };
        let Some(generation) = self.confirm_presence.begin_exit() else {
            return (false, None);
        };
        self.confirm_focused_action = None;
        let effect = if confirmed {
            match confirm {
                WorkspaceOverlayConfirmKind::CommandHistoryClear { all } => {
                    Some(WorkspaceOverlayConfirmEffect::ClearCommandHistory { all: *all })
                }
                WorkspaceOverlayConfirmKind::SettingsReset => {
                    Some(WorkspaceOverlayConfirmEffect::ResetSettings)
                }
                WorkspaceOverlayConfirmKind::NodeDisconnect {
                    node_id,
                    remove_after_disconnect,
                    ..
                } => Some(WorkspaceOverlayConfirmEffect::DisconnectNode {
                    node_id: node_id.clone(),
                    remove_after_disconnect: *remove_after_disconnect,
                }),
                WorkspaceOverlayConfirmKind::LegalNotice
                | WorkspaceOverlayConfirmKind::ThirdPartyNotices
                | WorkspaceOverlayConfirmKind::NativeUpdateReleaseNotes => None,
            }
        } else {
            None
        };
        self.confirm_exit_task = None;
        if delay.is_zero() {
            self.finish_confirm_exit(generation, cx);
            return (true, effect);
        }
        let timer = cx.background_executor().timer(delay);
        self.confirm_exit_task = Some(cx.spawn(async move |overlay, cx| {
            timer.await;
            let _ = overlay.update(cx, |overlay, cx| {
                overlay.finish_confirm_exit(generation, cx);
            });
        }));
        cx.notify();
        (true, effect)
    }

    fn finish_confirm_exit(&mut self, generation: u64, cx: &mut Context<Self>) {
        self.confirm_exit_task = None;
        if self.confirm.is_some() && self.confirm_presence.finish_exit(generation) {
            self.confirm = None;
            self.confirm_presence.reopen();
            self.confirm_focused_action = None;
            cx.notify();
        }
    }

    fn drain_notices(&mut self, cx: &mut Context<Self>) -> bool {
        let mut changed = false;
        let now = cx.background_executor().now();
        let remaining = self.notice_tx.drain(|notice| {
            let important = important_notice(&notice);
            self.transients
                .push_prioritized(notice, WORKSPACE_NOTICE_TTL, None, now, important);
            changed = true;
        });
        if changed {
            self.schedule_next_deadline(cx);
            cx.notify();
        }
        remaining
    }

    pub(in crate::workspace) fn finish_ssh_preflight_card(
        &mut self,
        attempt_id: &str,
        error: Option<&str>,
        cx: &mut Context<Self>,
    ) {
        // A late worker must not recreate a dismissed or superseded attempt.
        let Some(card) = self.progress.cards().get(attempt_id) else {
            return;
        };
        if card.latest.status != ConnectionTraceStatus::Running {
            return;
        }
        let mut event = card.latest.clone();
        if let Some(message) = error {
            event.status = ConnectionTraceStatus::Failed;
            event.detail = Some(oxideterm_ai::sanitize_for_ai(message));
        } else {
            event.status = ConnectionTraceStatus::Cancelled;
        }
        self.apply_intent(
            WorkspaceOverlayIntent::ConnectionTraceEvents(vec![event]),
            cx,
        );
    }

    fn apply_connection_trace_events(
        &mut self,
        events: Vec<ConnectionTraceEvent>,
        now: Instant,
    ) -> bool {
        self.progress
            .apply(events, now, self.transients.control_exit_duration)
    }
    fn dismiss_connection_trace(&mut self, attempt_id: &str, now: Instant) -> bool {
        self.progress
            .dismiss(attempt_id, now, self.transients.control_exit_duration)
    }

    fn schedule_next_deadline(&mut self, cx: &mut Context<Self>) {
        let next = self.next_deadline();
        if self.armed_deadline == next
            && self.terminal_font_size_hud.is_none()
            && self.zen_hint.is_none()
        {
            return;
        }
        self.armed_deadline = next;
        self.deadline_generation = self.deadline_generation.wrapping_add(1);
        self.deadline_task.take();
        let Some(deadline) = next else {
            return;
        };
        let generation = self.deadline_generation;
        self.deadline_task = Some(at_deadline(deadline, cx, move |overlay, now, cx| {
            overlay.handle_deadline_generation(generation, now, cx)
        }));
    }
    fn handle_deadline_generation(
        &mut self,
        generation: u64,
        now: Instant,
        cx: &mut Context<Self>,
    ) {
        if self.deadline_generation != generation {
            return;
        }
        self.armed_deadline = None;
        if self.process_due_deadlines(now) {
            cx.notify();
        }
        self.schedule_next_deadline(cx);
    }

    fn process_due_deadlines(&mut self, now: Instant) -> bool {
        let mut changed = self.transients.process_due_deadlines(now);
        if self
            .zen_hint
            .as_ref()
            .is_some_and(|hint| hint.expires_at <= now)
        {
            self.zen_hint = None;
            changed = true;
        }
        if self
            .terminal_font_size_hud
            .is_some_and(|hud| hud.expires_at <= now)
        {
            self.terminal_font_size_hud = None;
            changed = true;
        }

        changed
            | self
                .progress
                .advance(now, self.transients.control_exit_duration)
    }

    fn next_deadline(&self) -> Option<Instant> {
        let mut next = self.transients.next_deadline();
        next = min_deadline(next, self.zen_hint.as_ref().map(|hint| hint.expires_at));
        next = min_deadline(next, self.terminal_font_size_hud.map(|hud| hud.expires_at));
        min_deadline(next, self.progress.next_deadline())
    }

    pub(in crate::workspace) fn render_layers(
        &self,
        tokens: &ThemeTokens,
        i18n: &I18n,
        mono_font_family: SharedString,
        native_update: AnyElement,
        card_host: Option<(&WorkspaceApp, WeakEntity<WorkspaceApp>)>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut layers = Vec::new();
        layers.extend(self.transients.render_tooltip(tokens));
        if let Some(hint) = &self.zen_hint
            && hint.expires_at > cx.background_executor().now()
        {
            layers.push(render_zen_hint(tokens, &hint.label));
        }
        layers.push(self.render_toasts(tokens, native_update, cx));
        // Connection cards use a deferred layer and must yield while the MFA dialog owns input.
        if let Some((workspace, owner)) = card_host {
            if let Some(connection_cards) =
                self.render_connection_cards(tokens, i18n, workspace, owner, cx)
            {
                layers.push(connection_cards);
            }
        }
        if let Some(hud) = self.terminal_font_size_hud {
            layers.push(render_terminal_font_size_hud(
                tokens,
                mono_font_family,
                hud.font_size,
            ));
        }
        layers
    }

    fn render_toasts(
        &self,
        tokens: &ThemeTokens,
        native_update: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        self.transients
            .render_toasts(
                tokens,
                |notice| ToastContent {
                    title: notice.title.clone(),
                    description: notice.description.clone(),
                    status_text: notice.status_text.clone(),
                    progress: notice.progress,
                    variant: toast_variant_from_terminal(notice.variant),
                },
                |action| action.label.clone(),
                Rc::new(move |request, window, cx| {
                    let action = owner
                        .update(cx, |this, cx| {
                            let now = cx.background_executor().now();
                            let action = match &request {
                                ToastRequest::Invoke(id) => this.transients.action(*id).cloned(),
                                _ => None,
                            };
                            let changed = match request {
                                ToastRequest::Invoke(id) | ToastRequest::Dismiss(id) => {
                                    this.transients.begin_standard_exit(id, now)
                                }
                                ToastRequest::DismissProgress(key) => {
                                    this.transients.dismiss_plugin_progress(&key, now)
                                }
                            };
                            if changed {
                                this.schedule_next_deadline(cx);
                                cx.notify();
                            }
                            action
                        })
                        .ok()
                        .flatten();
                    if let Some(action) = action {
                        let _ = action
                            .workspace
                            .update(cx, |workspace, cx| match action.target {
                                NoticeActionTarget::Plugin(id) => {
                                    workspace.open_required_plugin(&id, window, cx)
                                }
                                NoticeActionTarget::SshTerminal(node) => {
                                    let _ = workspace
                                        .queue_ssh_terminal_tab_for_sidebar_node(node, window, cx);
                                }
                                NoticeActionTarget::AppearanceSettings(scheme) => {
                                    workspace.open_appearance_settings(scheme, window, cx)
                                }
                            });
                    }
                }),
            )
            .child(native_update)
            .into_any_element()
    }
    fn render_connection_cards(
        &self,
        tokens: &ThemeTokens,
        i18n: &I18n,
        workspace: &WorkspaceApp,
        owner: WeakEntity<WorkspaceApp>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let overlay = cx.entity();
        self.progress.render(
            tokens,
            i18n,
            |trace, event, diagnostic| {
                ssh_diagnostic::render(workspace, owner.clone(), trace, event, diagnostic, cx)
            },
            move |attempt, cx| {
                let _ = overlay.update(cx, |overlay, cx| {
                    if overlay.dismiss_connection_trace(attempt, cx.background_executor().now()) {
                        overlay.schedule_next_deadline(cx);
                        cx.notify();
                    }
                });
            },
        )
    }

    #[cfg(test)]
    fn notice_wake(&self) -> delivery::ActiveDeliveryWake {
        self._notice_wake.clone()
    }
}

fn render_zen_hint(tokens: &ThemeTokens, label: &str) -> AnyElement {
    let modern = tokens.is_modern_shell();
    let card_radius = if modern {
        tokens.radii.modern_toast_pill()
    } else {
        tokens.radii.md
    };
    let card_border = if modern {
        oxideterm_gpui_ui::surface::modern_popover_border_color(tokens)
    } else {
        rgb(tokens.ui.border)
    };
    let card = div()
        .rounded(px(card_radius))
        .when(modern, |card| card.clip_rounded())
        .border_1()
        .border_color(card_border)
        .bg(rgba((tokens.ui.bg_elevated << 8) | 0xe6))
        .px(px(16.0))
        .py(px(8.0))
        .text_size(px(14.0))
        .line_height(px(20.0))
        .text_color(rgb(tokens.ui.text_muted))
        .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(tokens))
        .child(label.to_owned());
    div()
        .absolute()
        .left_0()
        .right_0()
        .bottom(px(24.0))
        .flex()
        .justify_center()
        .child(oxideterm_gpui_ui::motion::zoom_fade_in_y(
            tokens,
            "workspace-zen-hint",
            card,
            8.0,
            0.94,
            gpui::point(0.5, 1.0),
            oxideterm_gpui_ui::motion::MotionDuration::Control,
        ))
        .into_any_element()
}

fn render_terminal_font_size_hud(
    tokens: &ThemeTokens,
    mono_font_family: SharedString,
    font_size: i64,
) -> AnyElement {
    let modern = tokens.is_modern_shell();
    let card_radius = if modern {
        tokens.radii.modern_toast_pill()
    } else {
        tokens.radii.sm
    };
    let card_border = if modern {
        oxideterm_gpui_ui::surface::modern_popover_border_color(tokens)
    } else {
        rgb(tokens.ui.border)
    };
    let card = div()
        .rounded(px(card_radius))
        .when(modern, |card| card.clip_rounded())
        .border_1()
        .border_color(card_border)
        .bg(rgba(
            (tokens.ui.bg_elevated << 8) | TERMINAL_FONT_SIZE_HUD_BACKGROUND_ALPHA,
        ))
        .px(px(TERMINAL_FONT_SIZE_HUD_HORIZONTAL_PADDING))
        .py(px(TERMINAL_FONT_SIZE_HUD_VERTICAL_PADDING))
        .flex()
        .items_baseline()
        .font_family(mono_font_family)
        .shadow(oxideterm_gpui_ui::surface::theme_overlay_shadow(tokens))
        .child(
            div()
                .text_size(px(TERMINAL_FONT_SIZE_HUD_VALUE_TEXT_SIZE))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(tokens.ui.text))
                .child(font_size.to_string()),
        )
        .child(
            div()
                .ml(px(TERMINAL_FONT_SIZE_HUD_UNIT_GAP))
                .text_size(px(TERMINAL_FONT_SIZE_HUD_UNIT_TEXT_SIZE))
                .font_weight(gpui::FontWeight::NORMAL)
                .text_color(rgb(tokens.ui.text_muted))
                .child("px"),
        );
    // Zoom the pill itself rather than fading the full-screen wrapper so font
    // step updates scale cleanly around the badge center.
    let layer = div()
        .absolute()
        .top_0()
        .right_0()
        .bottom_0()
        .left_0()
        .flex()
        .items_center()
        .justify_center()
        .child(oxideterm_gpui_ui::motion::zoom_fade_in_y(
            tokens,
            "terminal-font-size-hud",
            card,
            6.0,
            0.92,
            gpui::point(0.5, 0.5),
            oxideterm_gpui_ui::motion::MotionDuration::Micro,
        ));
    deferred(layer)
        .with_priority(oxideterm_gpui_ui::modal::TAURI_TOOLTIP_LAYER_PRIORITY)
        .into_any_element()
}

fn clean_notice(mut notice: TerminalNotice) -> TerminalNotice {
    notice.title = oxideterm_audit::redact_owned(notice.title);
    notice.description = notice.description.map(oxideterm_audit::redact_owned);
    notice.status_text = notice.status_text.map(oxideterm_audit::redact_owned);
    notice
}

fn important_notice(notice: &TerminalNotice) -> bool {
    matches!(
        notice.variant,
        TerminalNoticeVariant::Error | TerminalNoticeVariant::Warning
    )
}

fn log_ui_notice(notice: &TerminalNotice, source: &'static str) {
    // Mirror every user-visible toast into the main log with secret redaction so
    // reported UI errors always carry an exact timestamp in oxideterm-native.log.
    let title = &notice.title;
    let detail_str = notice.description.as_deref().unwrap_or_default();
    match notice.variant {
        TerminalNoticeVariant::Error => {
            tracing::warn!(
                source,
                variant = "error",
                title = %title.as_str(),
                detail = %detail_str,
                "UI error notice"
            );
        }
        TerminalNoticeVariant::Warning => {
            tracing::warn!(
                source,
                variant = "warning",
                title = %title.as_str(),
                detail = %detail_str,
                "UI warning notice"
            );
        }
        TerminalNoticeVariant::Success => {
            tracing::debug!(
                source,
                variant = "success",
                title = %title.as_str(),
                detail = %detail_str,
                "UI notice"
            );
        }
        TerminalNoticeVariant::Default => {
            tracing::debug!(
                source,
                variant = "default",
                title = %title.as_str(),
                detail = %detail_str,
                "UI notice"
            );
        }
    }
}

pub(in crate::workspace) fn toast_variant_from_terminal(
    variant: TerminalNoticeVariant,
) -> ToastVariant {
    match variant {
        TerminalNoticeVariant::Default => ToastVariant::Default,
        TerminalNoticeVariant::Success => ToastVariant::Success,
        TerminalNoticeVariant::Error => ToastVariant::Error,
        TerminalNoticeVariant::Warning => ToastVariant::Warning,
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;

    fn ble_trace_event(stage: ConnectionTraceStage) -> ConnectionTraceEvent {
        ConnectionTraceEvent {
            diagnostic: None,
            attempt_id: "attempt-1".to_string(),
            node_id: NodeId::new("node-1"),
            stage,
            status: ConnectionTraceStatus::Running,
            progress: 0.0,
            elapsed_ms: 0,
            detail: None,
            label: None,
            endpoint: None,
            step_index: None,
            total_steps: None,
            mode: ConnectionTraceMode::Connect,
        }
    }

    #[gpui::test]
    fn running_stage_updates_arm_the_coalesced_flush(cx: &mut TestAppContext) {
        let overlay = cx.new(|cx| WorkspaceOverlayEntity::new(Duration::from_millis(90), cx));
        overlay.update(cx, |overlay, _cx| {
            let started = Instant::now();
            assert!(overlay.apply_connection_trace_events(
                vec![ble_trace_event(ConnectionTraceStage::BleOpeningAdapter)],
                started,
            ));

            // A stage change only updates `latest`; the card must still report the
            // intent as changed so the owner arms the coalescing timer.
            let dispatched_at = started + Duration::from_millis(50);
            assert!(overlay.apply_connection_trace_events(
                vec![ble_trace_event(ConnectionTraceStage::BleScanning)],
                dispatched_at,
            ));
            let card = overlay.progress.cards().get("attempt-1").unwrap();
            assert_eq!(card.latest.stage, ConnectionTraceStage::BleScanning);
            assert_eq!(
                card.displayed.as_ref().unwrap().stage,
                ConnectionTraceStage::BleOpeningAdapter
            );
            assert!(card.flush_deadline.is_some());

            assert!(overlay.process_due_deadlines(
                dispatched_at + CONNECTION_TRACE_UPDATE_COALESCE + Duration::from_millis(1)
            ));
            let card = overlay.progress.cards().get("attempt-1").unwrap();
            assert_eq!(
                card.displayed.as_ref().unwrap().stage,
                ConnectionTraceStage::BleScanning
            );
            assert!(card.flush_deadline.is_none());

            // A BLE ready event must keep the card for the success TTL: the
            // scan→match→verify sequence can finish in milliseconds, so an
            // immediate removal would flash the card instead of confirming it.
            let mut ready = ble_trace_event(ConnectionTraceStage::BleReady);
            ready.status = ConnectionTraceStatus::Ready;
            let ready_at = dispatched_at + CONNECTION_TRACE_UPDATE_COALESCE;
            assert!(overlay.apply_connection_trace_events(vec![ready], ready_at));
            let card = overlay.progress.cards().get("attempt-1").unwrap();
            assert_eq!(
                card.displayed.as_ref().unwrap().stage,
                ConnectionTraceStage::BleReady
            );
            assert!(card.expires_at.is_some());

            assert!(overlay.process_due_deadlines(ready_at + CONNECTION_TRACE_SUCCESS_TTL));
            assert_eq!(
                overlay.progress.cards().get("attempt-1").unwrap().phase(),
                oxideterm_gpui_ui::motion::ExitPhase::Exiting
            );
        });
    }

    #[gpui::test]
    fn plugin_requirement_notices_route_install_and_enable_actions(cx: &mut TestAppContext) {
        let executable = std::env::current_exe().unwrap();
        let fixture_key = "OXIDETERM_CONNECTION_PLUGIN_NOTICE_TEST_DIR";
        let Some(fixture_dir) = std::env::var_os(fixture_key) else {
            // Portable storage keeps this real-workspace regression away from user plugins.
            let directory = tempfile::tempdir_in(executable.parent().unwrap()).unwrap();
            let child = directory.path().join(executable.file_name().unwrap());
            fs::hard_link(&executable, &child).unwrap();
            fs::write(directory.path().join("portable"), []).unwrap();
            let output = std::process::Command::new(child)
                .arg(cx.test_function_name().unwrap())
                .arg("--nocapture")
                .env(fixture_key, directory.path())
                .env_remove("APPIMAGE")
                .current_dir(directory.path())
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{}\n{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            return;
        };
        let settings_path = default_settings_path();
        assert!(settings_path.starts_with(PathBuf::from(fixture_dir)));
        let mut settings = SettingsStore::load_from_path(settings_path).unwrap();
        settings.settings_mut().general.language = oxideterm_settings::Language::En;
        settings.settings_mut().ssh_config.auto_load_hosts = false;
        settings.settings_mut().onboarding_completed = true;
        settings.save().unwrap();
        // The full workspace owns real background workers and filesystem watches.
        cx.executor().allow_parking();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(workspace, window, cx)
        });
        let workspace = shell.read_with(cx, |shell, _| shell.session_entity());
        for (protocol, name, id) in [
            (
                Some(oxideterm_remote_desktop::RemoteDesktopProtocol::Rdp),
                "RDP",
                "com.oxideterm.remote-desktop.rdp",
            ),
            (
                Some(oxideterm_remote_desktop::RemoteDesktopProtocol::Vnc),
                "VNC",
                "com.oxideterm.remote-desktop.vnc",
            ),
            (
                Some(oxideterm_remote_desktop::RemoteDesktopProtocol::Spice),
                "SPICE",
                "com.oxideterm.remote-desktop.spice",
            ),
            (None, "Mosh", "com.oxideterm.terminal.mosh"),
            (None, "Eternal Terminal", "com.oxideterm.terminal.et"),
            (None, "Codex", "com.oxideterm.acp.codex"),
        ] {
            cx.update(|window, cx| workspace.update(cx, |workspace, cx| {
                let acp_agent_id = if id == "com.oxideterm.acp.codex" {
                    workspace.edit_settings(|settings| oxideterm_settings_model::ai_add_acp_plugin_agent(settings, id, name), cx);
                    Some(workspace.settings_store.settings().ai.acp_agents.iter()
                        .find(|agent| agent.plugin_id.as_deref() == Some(id)).unwrap().id.clone())
                } else { None };
                if let Some(protocol) = protocol {
                    workspace.open_remote_desktop_connection_for_connection(
                        oxideterm_remote_desktop::RemoteDesktopConnectionProfile {
                            pre_connect_command: None,
                            id: "restored-profile".into(),
                            label: "Restored profile".into(),
                            protocol,
                            endpoint: oxideterm_remote_desktop::RemoteDesktopEndpoint::for_protocol("fixture.invalid", protocol),
                            transport_endpoint: None,
                            shared_folder: None,
                            shared_folder_writable: false,
                            socks_proxy: None,
                            username: None,
                            domain: None,
                            credential_ref: None,
                            read_only: false,
                            session_options: Default::default(),
                        }, None, None, None, window, cx,
                    );
                } else if let Some(agent_id) = &acp_agent_id {
                    workspace.test_ai_acp_agent(agent_id.clone(), cx);
                } else {
                    workspace.show_required_plugin_notice(id, name, cx);
                }
                let overlay = workspace.overlay.read(cx);
                let toast = overlay.transients.standard_toasts.last().unwrap();
                assert_eq!(toast.notice.title, format!("The {name} plugin is not installed. Install it from the plugin marketplace, then retry."));
                let action = toast.action.as_ref().unwrap();
                assert_eq!(action.target, NoticeActionTarget::Plugin(id.to_string()));
                assert_eq!(action.label, "Plugin Marketplace");
                assert_eq!(action.workspace.upgrade().unwrap().entity_id(), cx.entity().entity_id());
                workspace.open_required_plugin(id, window, cx);
                assert_eq!(workspace.plugin_manager_state(cx).active_tab, plugin_manager::NativePluginManagerTab::Marketplace);
                assert_eq!(workspace.plugin_manager_state(cx).marketplace_search_draft, id);
                let directory = plugin_host::native_plugins_dir(workspace.settings_store.path()).join(id);
                fs::create_dir_all(directory.join("bin")).unwrap();
                fs::write(directory.join("bin/helper"), b"disabled provider fixture").unwrap();
                let (kind, contributes) = match protocol {
                    Some(protocol) => ("remote-desktop", serde_json::json!({
                        "remoteDesktop": {"protocol": protocol.provider_id(), "protocolVersion": 1}
                    })),
                    None if id == "com.oxideterm.terminal.mosh" => ("terminal-transport", serde_json::json!({
                        "terminalTransport": {"protocol": "mosh", "protocolVersion": 1}
                    })),
                    None if id == "com.oxideterm.terminal.et" => ("helper", serde_json::json!({
                        "helper": {"feature": "terminal-transport", "protocol": "oxideterm-et", "protocolVersion": 1}
                    })),
                    None => ("acp", serde_json::Value::Null),
                };
                fs::write(directory.join("plugin.json"), serde_json::to_vec(&serde_json::json!({
                    "id": id, "name": name, "version": "0.1.0",
                    "runtime": {"kind": kind, "entry": "bin/helper"},
                    "contributes": contributes,
                    "engines": {"oxideterm": ">=2.2.2"}
                })).unwrap()).unwrap();
                let registry = plugin_host::NativePluginRegistry::discover(workspace.settings_store.path());
                workspace.plugin_entity.update(cx, |plugins, cx| plugins.replace_registry(registry, cx));
                if let Some(agent_id) = &acp_agent_id {
                    workspace.test_ai_acp_agent(agent_id.clone(), cx);
                } else {
                    workspace.show_required_plugin_notice(id, name, cx);
                }
                let toast = workspace.overlay.read(cx).transients.standard_toasts.last().unwrap();
                assert_eq!(toast.notice.title, format!("The installed {name} plugin is unavailable. Enable or update it in Plugin Manager, then retry."));
                assert_eq!(toast.action.as_ref().unwrap().label, "Manage plugin");
                assert_eq!(toast.action.as_ref().unwrap().target, NoticeActionTarget::Plugin(id.to_string()));
                workspace.open_required_plugin(id, window, cx);
                assert_eq!(workspace.plugin_manager_state(cx).active_tab, plugin_manager::NativePluginManagerTab::Installed);
            }));
        }
    }

    #[gpui::test]
    async fn palette_open_failures_are_visible_without_session_manager(cx: &mut TestAppContext) {
        use crate::workspace::session_manager::tests::{
            isolated_workspace_fixture, saved_connection_fixture,
        };
        use oxideterm_gpui_connections::launch::SshConnectionWorkerResult;

        let Some(fixture_dir) =
            isolated_workspace_fixture(cx, "OXIDETERM_PALETTE_FAILURE_TEST_DIR")
        else {
            return;
        };
        cx.executor().allow_parking();
        let settings_path = default_settings_path();
        let mut settings = SettingsStore::load_from_path(settings_path).unwrap();
        settings.settings_mut().onboarding_completed = true;
        settings.settings_mut().general.language = oxideterm_settings::Language::En;
        settings.settings_mut().ssh_config.auto_load_hosts = false;
        settings.settings_mut().onboarding_completed = true;
        settings.save().unwrap();

        let (shell, cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(workspace, window, cx)
        });
        let workspace = shell.read_with(cx, |shell, _| shell.session_entity());
        let directory = fixture_dir.join("saved-working-directory");
        fs::create_dir(&directory).unwrap();
        let overlay = workspace.read_with(cx, |workspace, _| workspace.overlay.clone());
        let initial = std::rc::Rc::new(std::cell::RefCell::new(std::collections::HashMap::new()));
        let observation = cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                workspace
                    .tokens
                    .apply_motion(oxideterm_theme::UiMotionProfile::Off);
                assert!(
                    workspace
                        .tabs(cx)
                        .iter()
                        .all(|tab| tab.kind != TabKind::SessionManager)
                );
                workspace
                    .connection_store
                    .upsert_local_terminal_profile(
                        oxideterm_connections::SaveLocalTerminalProfileRequest {
                            pre_connect_command: None,
                            name: "Unavailable palette profile".into(),
                            cwd: Some(directory.to_string_lossy().into_owned()),
                            ..Default::default()
                        },
                    )
                    .unwrap();
                fs::remove_dir(&directory).unwrap();
                // A cached search result can outlive its source in this window.
                let cached_target = oxideterm_discovery::CatalogEntry {
                    row_id: "discovery:4:west42".into(),
                    source_id: "west".into(),
                    target_id: "42".into(),
                    source_name: "West".into(),
                    label: "Withdrawn discovery target".into(),
                    detail: None,
                    group_paths: vec![],
                    scope: None,
                    tags: vec![],
                };
                workspace
                    .connections
                    .session_manager
                    .update(cx, |manager, cx| {
                        manager.update_discovery(vec![cached_target], vec![], cx);
                    });
                // Fail inside the real worker before any network access.
                use oxideterm_connections::SavedAuth;
                let mut profile = saved_connection_fixture(SavedAuth::Agent);
                profile.name = "Palette preflight".into();
                profile.host = "fixture.invalid".into();
                profile.options.pre_connect_command = Some("exit 37".into());
                let mut routed = saved_connection_fixture(SavedAuth::Agent);
                routed.id = "routed".into();
                routed.name = "Palette jump gate".into();
                routed.host = "routed.invalid".into();
                routed.options.pre_connect_command = Some("exit 39".into());
                routed.proxy_chain.push(
                    serde_json::from_value(serde_json::json!({
                        "host": "jump.invalid", "username": "ops", "auth": { "type": "agent" }
                    }))
                    .unwrap(),
                );
                // The isolated portable home has no default identity.
                let mut missing = saved_connection_fixture(SavedAuth::Key {
                    key_path: String::new(),
                    has_passphrase: false,
                    passphrase_keychain_id: None,
                    plaintext_passphrase: None,
                });
                missing.id = "missing-key".into();
                missing.name = "Palette missing key".into();
                missing.host = "missing.invalid".into();
                let direct_id = profile.id.clone();
                for saved in [profile, routed, missing] {
                    workspace
                        .connection_store
                        .upsert_imported_connection(saved)
                        .unwrap();
                }
                for query in [
                    "Unavailable palette profile",
                    "Withdrawn discovery target",
                    "Palette missing key",
                    "Palette jump gate",
                    "Palette preflight",
                ] {
                    workspace.open_command_palette(window, cx);
                    workspace.command_palette.update(cx, |palette, cx| {
                        palette.push_query_text(query, cx);
                    });
                    workspace.handle_command_palette_key(
                        &KeyDownEvent {
                            keystroke: gpui::Keystroke::parse("enter").unwrap(),
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                    assert!(!workspace.command_palette.read(cx).is_open(), "{query}");
                }
                // Both opens must join the in-flight profile reads before this update returns.
                for id in [direct_id.as_str(), "routed"] {
                    assert!(workspace.tab_host.read(cx).saved_starts.contains_key(id));
                    workspace.open_saved_connection(id, window, cx);
                }
                assert!(
                    workspace
                        .tabs(cx)
                        .iter()
                        .all(|tab| tab.kind != TabKind::SessionManager)
                );

                // A worker may also return a failed handshake after the palette closed.
                let discovered = oxideterm_discovery::DiscoveryOrigin::new(
                    "east".into(),
                    "ssh".into(),
                    uuid::Uuid::new_v4(),
                );
                for (origin, message) in [
                    (Some(discovered), "Fixture SSH handshake failed"),
                    (None, "Saved SSH handshake failed"),
                ] {
                    let result = SshConnectionWorkerResult::Preflight {
                        config: SshConfig {
                            host: "fixture.invalid".into(),
                            discovery_origin: origin,
                            ..Default::default()
                        },
                        upstream_proxy: None,
                        title: "SSH".into(),
                        intent: SshConnectionIntent::Connect(Default::default()),
                        host: "fixture.invalid".into(),
                        port: 22,
                        checked_hop: None,
                        status: oxideterm_ssh::HostKeyStatus::Error {
                            message: message.into(),
                        },
                    };
                    let request = workspace
                        .connections
                        .flow
                        .update(cx, |flow, cx| {
                            flow.apply_ssh_worker_result(result, &workspace.i18n, cx)
                        })
                        .unwrap();
                    workspace.dispatch_connections_request(request, Some(window), cx);
                }
                assert_eq!(
                    workspace
                        .connections
                        .session_manager
                        .read(cx)
                        .status
                        .as_deref(),
                    Some("Saved SSH handshake failed")
                );
                // Observe the first displayed state, before either real worker can replace
                // it with its exit code. Exercise duplicate opens during preflight too.
                let observed = initial.clone();
                cx.observe_in(
                    &workspace.overlay,
                    window,
                    move |ws, overlay, window, cx| {
                        for (label, id) in [
                            ("Palette preflight", direct_id.as_str()),
                            ("Palette jump gate", "routed"),
                        ] {
                            let mut seen = observed.borrow_mut();
                            if seen.contains_key(label) {
                                continue;
                            }
                            let cards = overlay.read(cx).progress.cards();
                            let Some(event) = cards
                                .values()
                                .filter_map(|card| card.displayed.as_ref())
                                .find(|event| event.label.as_deref() == Some(label))
                            else {
                                continue;
                            };
                            assert_eq!(event.status, ConnectionTraceStatus::Running);
                            assert_eq!(event.detail.as_deref(), Some("Preparing connection"));
                            seen.insert(label, event.attempt_id.clone());
                            let before = cards.keys().cloned().collect::<Vec<_>>();
                            ws.open_saved_connection(id, window, cx);
                            let cards = overlay.read(cx).progress.cards();
                            assert!(
                                before.iter().all(|attempt| cards.contains_key(attempt)),
                                "duplicate open restarted preflight for {id}"
                            );
                            assert!(
                                !ws.tab_host.read(cx).saved_starts.contains_key(id),
                                "duplicate open scheduled another profile read for {id}"
                            );
                        }
                    },
                )
            })
        });
        cx.run_until_parked();
        drop(observation);
        let attempts = ["Palette preflight", "Palette jump gate"].map(|label| {
            initial
                .borrow()
                .get(label)
                .unwrap_or_else(|| panic!("no visible card for {label}"))
                .clone()
        });
        overlay.read_with(cx, |overlay, _| {
            let missing = overlay
                .progress
                .cards()
                .values()
                .filter_map(|card| card.displayed.as_ref())
                .find(|event| event.label.as_deref() == Some("Palette missing key"))
                .expect("no visible card for Palette missing key");
            assert_eq!(missing.status, ConnectionTraceStatus::Failed);
            assert_eq!(missing.detail.as_deref(), Some("No default SSH key found"));
        });
        overlay.read_with(cx, |overlay, _| {
            assert_eq!(
                overlay
                    .transients
                    .standard_toasts
                    .iter()
                    .map(|toast| (
                        toast.notice.title.as_str(),
                        toast.notice.description.as_deref(),
                        toast.notice.variant
                    ))
                    .collect::<Vec<_>>(),
                [
                    (
                        "The startup directory is unavailable. Edit the session to choose an existing directory.",
                        None,
                        TerminalNoticeVariant::Error,
                    ),
                    (
                        "Connection Failed",
                        Some("Target has changed. Refresh the source."),
                        TerminalNoticeVariant::Error,
                    ),
                    (
                        "Connection Failed",
                        Some("Fixture SSH handshake failed"),
                        TerminalNoticeVariant::Error,
                    ),
                ]
            );
        });
        let error_border: gpui::Hsla = workspace.read_with(cx, |workspace, _| {
            // Match the error card's 40% border, not the tinted icon badge.
            rgba((workspace.tokens.ui.error << 8) | 0x66).into()
        });
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let quads = window.painted_quads();
            assert!(
                quads.iter().any(|border_quad| {
                    border_quad.border_color == error_border.into()
                        && border_quad.border_widths != gpui::Edges::default()
                        && quads.iter().any(|bg_quad| {
                            bg_quad.bounds == border_quad.bounds
                                && bg_quad
                                    .content_mask
                                    .bounds
                                    .contains(&bg_quad.bounds.center())
                                && bg_quad.background.as_solid().is_some_and(|bg| bg.a >= 0.85)
                        })
                }),
                "the error toast must be painted in the current window"
            );
        });

        cx.condition(&overlay, |overlay, _| {
            attempts.iter().all(|attempt| {
                overlay
                    .progress
                    .cards()
                    .get(attempt)
                    .and_then(|card| card.displayed.as_ref())
                    .is_some_and(|event| event.status == ConnectionTraceStatus::Failed)
            })
        })
        .await;
        overlay.read_with(cx, |overlay, _| {
            for (attempt, code) in attempts.iter().zip([37, 39]) {
                let failed = overlay.progress.cards()[attempt]
                    .displayed
                    .as_ref()
                    .unwrap();
                assert_eq!(
                    failed.detail.as_deref(),
                    Some(format!("Pre-connect command failed with exit code {code}").as_str())
                );
            }
        });
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("connection-card").is_some());
    }

    #[gpui::test]
    async fn ssh_form_retry_replaces_the_error_and_ignores_late_failure(cx: &mut TestAppContext) {
        use crate::workspace::session_manager::tests::isolated_workspace_fixture;
        use oxideterm_gpui_connections::{
            NewConnectionForm, SshAuthTab, form_state::NewConnectionSubmitAction,
        };

        let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_SSH_FORM_RETRY_DIR") else {
            return;
        };
        cx.executor().allow_parking();
        let mut settings = SettingsStore::load_from_path(default_settings_path()).unwrap();
        settings.settings_mut().general.language = oxideterm_settings::Language::En;
        settings.settings_mut().ssh_config.auto_load_hosts = false;
        settings.settings_mut().onboarding_completed = true;
        settings.save().unwrap();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(workspace, window, cx)
        });
        let workspace = shell.read_with(cx, |shell, _| shell.session_entity());
        let overlay = workspace.update(cx, |workspace, cx| {
            let mut form = NewConnectionForm::default();
            form.host = "retry.invalid".into();
            form.auth_tab = SshAuthTab::Agent;
            workspace
                .connections
                .flow
                .update(cx, |flow, cx| flow.replace_form(form, cx));
            workspace.overlay.clone()
        });
        let mut previous: Option<String> = None;
        for code in [40, 41] {
            let attempt = cx.update(|window, cx| {
                workspace.update(cx, |workspace, cx| {
                    workspace.connections.flow.update(cx, |flow, _| {
                        flow.form.form.as_mut().unwrap().pre_connect_command =
                            format!("exit {code}");
                    });
                    workspace.submit_new_connection_form_with_action(
                        NewConnectionSubmitAction::Connect,
                        window,
                        cx,
                    );
                    if let Some(old) = previous.as_deref() {
                        workspace.finish_ssh_preflight_card(old, Some("Late failure"), cx);
                    }
                    let mut cards = overlay.read(cx).progress.cards().values();
                    let current = cards.next().unwrap().displayed.as_ref().unwrap();
                    assert!(cards.next().is_none(), "an earlier failure survived retry");
                    assert_ne!(previous.as_ref(), Some(&current.attempt_id));
                    assert_eq!(current.status, ConnectionTraceStatus::Running);
                    current.attempt_id.clone()
                })
            });
            cx.condition(&overlay, |overlay, _| {
                overlay.progress.cards()[&attempt].latest.status == ConnectionTraceStatus::Failed
            })
            .await;
            overlay.read_with(cx, |overlay, _| {
                let failed = overlay.progress.cards()[&attempt]
                    .displayed
                    .as_ref()
                    .unwrap();
                assert_eq!(
                    failed.detail.as_deref(),
                    Some(format!("Pre-connect command failed with exit code {code}").as_str())
                );
            });
            previous = Some(attempt);
        }
    }

    #[gpui::test]
    async fn verified_ssh_launch_keeps_the_preflight_card_until_node_failure(
        cx: &mut TestAppContext,
    ) {
        use crate::workspace::session_manager::tests::isolated_workspace_fixture;

        let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_PREFLIGHT_HANDOFF_DIR") else {
            return;
        };
        cx.executor().allow_parking();
        let mut settings = SettingsStore::load_from_path(default_settings_path()).unwrap();
        settings.settings_mut().onboarding_completed = true;
        settings.settings_mut().ssh_config.auto_load_hosts = false;
        settings.save().unwrap();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let workspace = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(workspace, window, cx)
        });
        let workspace = shell.read_with(cx, |shell, _| shell.session_entity());
        let (overlay, attempt, node_id) = cx.update(|window, cx| {
            workspace.update(cx, |workspace, cx| {
                // Enter at the verified boundary with a local gate that stops the actual node
                // worker before dialing. Its terminal error must replace the preflight stage.
                workspace
                    .tokens
                    .apply_motion(oxideterm_theme::UiMotionProfile::Off);
                let config = SshConfig {
                    host: "handoff.invalid".into(),
                    username: "operator".into(),
                    pre_connect_command: Some("exit 38".into()),
                    ..Default::default()
                };
                let mut intent = SshConnectionIntent::Connect(Default::default());
                let event = workspace.connections.flow.update(cx, |flow, _| {
                    let event = flow
                        .begin_terminal_preflight(
                            &mut intent,
                            &config,
                            "Handoff",
                            &workspace.i18n,
                            None,
                        )
                        .unwrap();
                    flow.claim_terminal_preflight(&mut intent).unwrap();
                    event
                });
                let attempt = event.attempt_id.clone();
                workspace.apply_workspace_runtime_connection_trace_event(event, cx);
                workspace.continue_verified_ssh_flow(config, "Handoff".into(), intent, window, cx);
                let nodes = workspace.node_router.root_node_ids();
                let [node_id] = nodes.as_slice() else {
                    panic!("expected one SSH root")
                };
                (workspace.overlay.clone(), attempt, node_id.clone())
            })
        });
        cx.condition(&overlay, |overlay, _| {
            overlay
                .progress
                .cards()
                .values()
                .any(|card| card.latest.status == ConnectionTraceStatus::Failed)
        })
        .await;
        overlay.read_with(cx, |overlay, _| {
            let cards = overlay
                .progress
                .cards()
                .values()
                .filter_map(|card| card.displayed.as_ref())
                .map(|event| (&event.attempt_id, &event.node_id, event.status))
                .collect::<Vec<_>>();
            assert_eq!(cards, [(&attempt, &node_id, ConnectionTraceStatus::Failed)]);
            // A local gate failed before any server could have rejected credentials.
            let event = &overlay.progress.cards()[&attempt].latest;
            assert_eq!(event.stage, ConnectionTraceStage::Preparing);
            assert_eq!(
                event.diagnostic.as_ref().unwrap().kind,
                oxideterm_ssh::SshFailureKind::Unknown
            );
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let toggle = cx.debug_bounds("ssh-diagnostic-details").unwrap();
        cx.simulate_click(toggle.center(), gpui::Modifiers::default());
        overlay.read_with(cx, |overlay, _| {
            assert!(overlay.progress.cards()[&attempt].details_open)
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let copy = cx.debug_bounds("ssh-diagnostic-copy").unwrap();
        cx.simulate_click(copy.center(), gpui::Modifiers::default());
        let report = cx.read_from_clipboard().unwrap().text().unwrap();
        assert!(report.contains("Stage: Preparing\nDiagnostic: SSH_UNKNOWN"));
        for private in [
            "operator",
            "handoff.invalid",
            "exit 38",
            &node_id.0,
            &attempt,
        ] {
            assert!(!report.contains(private));
        }
    }

    #[gpui::test]
    fn tooltip_delay_exit_reentry_and_replacement_cancel_stale_deadlines(cx: &mut TestAppContext) {
        let overlay = cx.new(|cx| WorkspaceOverlayEntity::new(Duration::from_millis(300), cx));
        overlay.update(cx, |overlay, _| {
            let start = Instant::now();
            overlay.transients.queue_tooltip(
                "cloud".into(),
                "Cloud sync".into(),
                10.0,
                20.0,
                start,
            );
            overlay.process_due_deadlines(start + Duration::from_millis(299));
            assert!(overlay.transients.tooltip.is_none());
            let shown = start + TOOLTIP_DELAY;
            overlay.process_due_deadlines(shown);
            assert_eq!(
                overlay.transients.tooltip.as_ref().unwrap().label,
                "Cloud sync"
            );
            assert!(!overlay.transients.queue_tooltip(
                "cloud".into(),
                "Cloud sync".into(),
                12.0,
                22.0,
                shown
            ));
            assert_eq!(overlay.transients.tooltip.as_ref().unwrap().x, 10.0);
            overlay.transients.clear_tooltip("cloud", shown);
            assert_eq!(overlay.next_deadline(), Some(shown + TOOLTIP_EXIT_DURATION));
            overlay.transients.queue_tooltip(
                "cloud".into(),
                "Cloud sync".into(),
                15.0,
                25.0,
                shown + Duration::from_millis(30),
            );
            overlay.process_due_deadlines(shown + TOOLTIP_EXIT_DURATION);
            let tooltip = overlay.transients.tooltip.as_ref().unwrap();
            assert_eq!(
                (tooltip.label.as_str(), tooltip.x, tooltip.y),
                ("Cloud sync", 15.0, 25.0)
            );
            let switch = shown + Duration::from_millis(100);
            overlay.transients.queue_tooltip(
                "tools".into(),
                "Host tools".into(),
                80.0,
                25.0,
                switch,
            );
            let tooltip = overlay.transients.tooltip.as_ref().unwrap();
            assert_eq!(tooltip.label, "Host tools");
            assert!(tooltip.switching);
            overlay.transients.clear_tooltip("cloud", switch);
            let exit = switch;
            overlay.transients.clear_tooltip("tools", exit);
            overlay
                .transients
                .clear_tooltip("tools", exit + Duration::from_millis(30));
            overlay.process_due_deadlines(exit + Duration::from_millis(89));
            assert_eq!(overlay.transients.tooltip.as_ref().unwrap().id, "tools");
            overlay.process_due_deadlines(exit + TOOLTIP_EXIT_DURATION);
            assert!(overlay.transients.tooltip.is_none());
            let warm = exit + Duration::from_millis(100);
            overlay
                .transients
                .queue_tooltip("theme".into(), "Theme".into(), 110.0, 25.0, warm);
            assert_eq!(overlay.transients.tooltip.as_ref().unwrap().id, "theme");
            overlay.transients.clear_tooltip("theme", warm);
            let cold = warm + TOOLTIP_REENTRY_WINDOW;
            overlay.process_due_deadlines(cold);
            overlay
                .transients
                .queue_tooltip("late".into(), "Delayed again".into(), 0.0, 0.0, cold);
            overlay.process_due_deadlines(cold + TOOLTIP_DELAY - Duration::from_millis(1));
            assert!(overlay.transients.tooltip.is_none());
            overlay.process_due_deadlines(cold + TOOLTIP_DELAY);
            assert_eq!(
                overlay.transients.tooltip.as_ref().unwrap().label,
                "Delayed again"
            );
            overlay.transients.clear_all_tooltips();
            let cancelled = cold + TOOLTIP_DELAY;
            overlay.transients.queue_tooltip(
                "cancelled".into(),
                "Never shown".into(),
                0.0,
                0.0,
                cancelled,
            );
            assert!(overlay.transients.tooltip.is_none());
            overlay.transients.clear_tooltip("cancelled", cancelled);
            overlay.process_due_deadlines(cancelled + TOOLTIP_DELAY);
            assert!(overlay.transients.tooltip.is_none());
        });
    }

    fn notice(index: usize) -> TerminalNotice {
        TerminalNotice {
            title: format!("notice-{index}"),
            description: None,
            status_text: None,
            progress: None,
            variant: TerminalNoticeVariant::Default,
        }
    }

    #[gpui::test]
    fn connection_trace_cards_handle_success_ttl_dismiss_and_retry_replacement(
        cx: &mut TestAppContext,
    ) {
        let overlay = cx.new(|cx| WorkspaceOverlayEntity::new(Duration::ZERO, cx));
        let event =
            |attempt_id: &str, node_id: &str, mode, stage, status, progress| ConnectionTraceEvent {
                diagnostic: None,
                attempt_id: attempt_id.to_string(),
                node_id: NodeId::new(node_id),
                stage,
                status,
                progress,
                elapsed_ms: 0,
                detail: None,
                label: None,
                endpoint: None,
                step_index: Some(1),
                total_steps: Some(1),
                mode,
            };

        overlay.update(cx, |overlay, _cx| {
            let now = Instant::now();
            let ready_at = now + Duration::from_millis(80);

            // Fast completion keeps the ready card for the success TTL, then expires it.
            overlay.apply_connection_trace_events(
                vec![
                    event(
                        "fast-attempt",
                        "fast-node",
                        ConnectionTraceMode::Connect,
                        ConnectionTraceStage::Queued,
                        ConnectionTraceStatus::Running,
                        5.0,
                    ),
                    event(
                        "fast-attempt",
                        "fast-node",
                        ConnectionTraceMode::Connect,
                        ConnectionTraceStage::Ready,
                        ConnectionTraceStatus::Ready,
                        100.0,
                    ),
                ],
                ready_at,
            );
            let card = overlay
                .progress
                .cards()
                .get("fast-attempt")
                .expect("completed SSH card stays visible long enough to play ready sweep");
            assert_eq!(
                card.displayed.as_ref().unwrap().stage,
                ConnectionTraceStage::Ready
            );
            assert_eq!(
                card.expires_at,
                Some(ready_at + CONNECTION_TRACE_SUCCESS_TTL)
            );
            assert!(overlay.process_due_deadlines(ready_at + CONNECTION_TRACE_SUCCESS_TTL));
            assert!(!overlay.progress.cards().contains_key("fast-attempt"));

            // Dismissing a card suppresses follow-up events until the workflow reaches Ready.
            overlay.apply_connection_trace_events(
                vec![event(
                    "dismissed-attempt",
                    "dismissed-node",
                    ConnectionTraceMode::Reconnect,
                    ConnectionTraceStage::Queued,
                    ConnectionTraceStatus::Running,
                    5.0,
                )],
                now,
            );
            assert!(overlay.dismiss_connection_trace("dismissed-attempt", now));
            overlay.apply_connection_trace_events(
                vec![event(
                    "dismissed-attempt",
                    "dismissed-node",
                    ConnectionTraceMode::Reconnect,
                    ConnectionTraceStage::Authentication,
                    ConnectionTraceStatus::Failed,
                    100.0,
                )],
                now,
            );
            assert!(
                overlay
                    .progress
                    .dismissed()
                    .iter()
                    .any(|attempt_id| attempt_id == "dismissed-attempt")
            );
            overlay.apply_connection_trace_events(
                vec![event(
                    "dismissed-attempt",
                    "dismissed-node",
                    ConnectionTraceMode::Reconnect,
                    ConnectionTraceStage::OpeningTransport,
                    ConnectionTraceStatus::Running,
                    30.0,
                )],
                now,
            );
            assert!(!overlay.progress.cards().contains_key("dismissed-attempt"));
            overlay.apply_connection_trace_events(
                vec![event(
                    "dismissed-attempt",
                    "dismissed-node",
                    ConnectionTraceMode::Reconnect,
                    ConnectionTraceStage::Ready,
                    ConnectionTraceStatus::Ready,
                    100.0,
                )],
                now,
            );
            assert!(overlay.progress.dismissed().is_empty());

            // A new retry attempt for the same node replaces its previous card.
            overlay.apply_connection_trace_events(
                vec![event(
                    "retry-attempt-1",
                    "retry-node",
                    ConnectionTraceMode::Reconnect,
                    ConnectionTraceStage::OpeningTransport,
                    ConnectionTraceStatus::Failed,
                    100.0,
                )],
                now,
            );
            overlay.apply_connection_trace_events(
                vec![event(
                    "retry-attempt-2",
                    "retry-node",
                    ConnectionTraceMode::Reconnect,
                    ConnectionTraceStage::OpeningTransport,
                    ConnectionTraceStatus::Running,
                    100.0,
                )],
                now,
            );
            assert_eq!(overlay.progress.cards().len(), 1);
            assert!(!overlay.progress.cards().contains_key("retry-attempt-1"));
            assert!(overlay.progress.cards().contains_key("retry-attempt-2"));

            // Retrying a saved profile after its failed temporary node was removed
            // must replace that error without removing an unrelated reconnect.
            let preflight = |id: &str| {
                oxideterm_gpui_connections::preflight::terminal_preflight_event(
                    NodeId::new("saved-profile"),
                    id.into(),
                    "Saved".into(),
                    "endpoint".into(),
                    "Checking".into(),
                )
            };
            overlay.apply_connection_trace_events(vec![preflight("first")], now);
            overlay.apply_connection_trace_events(
                vec![event(
                    "first",
                    "removed-node",
                    ConnectionTraceMode::Connect,
                    ConnectionTraceStage::Authentication,
                    ConnectionTraceStatus::Failed,
                    100.0,
                )],
                now,
            );
            assert_eq!(
                overlay.progress.cards()["first"].latest.node_id,
                NodeId::new("removed-node")
            );
            overlay.apply_connection_trace_events(vec![preflight("next")], now);
            assert!(!overlay.progress.cards().contains_key("first"));
            assert_eq!(
                overlay.progress.cards()["next"].latest.status,
                ConnectionTraceStatus::Running
            );
            assert!(overlay.progress.cards().contains_key("retry-attempt-2"));
        });
    }

    #[gpui::test]
    fn hidden_notice_delivery_continues_across_budgets_expires_and_stops_on_release(
        cx: &mut TestAppContext,
    ) {
        let overlay = cx.new(|cx| WorkspaceOverlayEntity::new(Duration::ZERO, cx));
        let sender = cx.read(|cx| overlay.read(cx).notice_sender());
        for index in 0..130 {
            sender.send(notice(index)).expect("overlay notice");
        }

        cx.run_until_parked();

        cx.read(|cx| {
            let overlay = overlay.read(cx);
            assert_eq!(overlay.transients.standard_toasts.len(), 130);
            assert_eq!(
                overlay.transients.standard_toasts[0].notice.title,
                "notice-0"
            );
            assert_eq!(
                overlay.transients.standard_toasts[129].notice.title,
                "notice-129"
            );
        });
        cx.executor().advance_clock(WORKSPACE_NOTICE_TTL);
        cx.run_until_parked();
        cx.read(|cx| assert!(overlay.read(cx).transients.standard_toasts.is_empty()));

        // Dropping the entity stops the background notice wake loop.
        let throttled = cx.new(|cx| WorkspaceOverlayEntity::new(Duration::from_millis(120), cx));
        let wake = cx.read(|cx| throttled.read(cx).notice_wake());
        drop(throttled);
        cx.update(|_cx| {});
        assert!(wake.is_stopped());
    }

    #[gpui::test]
    fn stale_deadline_generation_does_not_hide_newer_hud(cx: &mut TestAppContext) {
        let overlay = cx.new(|cx| WorkspaceOverlayEntity::new(Duration::ZERO, cx));
        let stale_generation = overlay.update(cx, |overlay, cx| {
            overlay.apply_intent(
                WorkspaceOverlayIntent::ShowTerminalFontSizeHud {
                    font_size: 14,
                    ttl: Duration::from_secs(60),
                },
                cx,
            );
            overlay.deadline_generation
        });
        overlay.update(cx, |overlay, cx| {
            overlay.apply_intent(
                WorkspaceOverlayIntent::ShowTerminalFontSizeHud {
                    font_size: 18,
                    ttl: Duration::from_secs(60),
                },
                cx,
            );
            overlay.handle_deadline_generation(
                stale_generation,
                Instant::now() + Duration::from_secs(120),
                cx,
            );
            assert_eq!(
                overlay.terminal_font_size_hud.map(|hud| hud.font_size),
                Some(18)
            );
        });
    }

    #[gpui::test]
    fn confirm_lifecycle_cancels_stale_exit_and_publishes_keys_once(cx: &mut TestAppContext) {
        let overlay = cx.new(|cx| WorkspaceOverlayEntity::new(Duration::ZERO, cx));
        overlay.update(cx, |overlay, cx| {
            overlay.open_confirm(WorkspaceOverlayConfirmKind::LegalNotice, cx);
            assert_eq!(
                overlay.begin_confirm_exit(false, Duration::from_secs(60), cx),
                (true, None)
            );
            assert!(overlay.confirm_exit_task.is_some());

            overlay.open_confirm(WorkspaceOverlayConfirmKind::NativeUpdateReleaseNotes, cx);
            assert!(overlay.confirm_exit_task.is_none());
            assert_eq!(
                overlay.confirm_snapshot(),
                Some(WorkspaceOverlayConfirmSnapshot {
                    kind: WorkspaceOverlayConfirmKind::NativeUpdateReleaseNotes,
                    phase: oxideterm_gpui_ui::motion::ExitPhase::Visible,
                    focused_action: None,
                })
            );

            overlay.open_confirm(
                WorkspaceOverlayConfirmKind::NodeDisconnect {
                    node_id: NodeId("node-a".to_string()),
                    display_name: Arc::from("Node A"),
                    remove_after_disconnect: false,
                },
                cx,
            );
            assert_eq!(
                overlay.handle_confirm_key("escape", false, false, cx),
                Some(WorkspaceOverlayConfirmKeyAction::Cancel)
            );
            assert_eq!(
                overlay.begin_confirm_exit(false, Duration::ZERO, cx),
                (true, None)
            );

            overlay.open_confirm(WorkspaceOverlayConfirmKind::SettingsReset, cx);
            assert_eq!(
                overlay.handle_confirm_key("end", false, false, cx),
                Some(WorkspaceOverlayConfirmKeyAction::Handled)
            );
            assert_eq!(
                overlay.handle_confirm_key("enter", false, false, cx),
                Some(WorkspaceOverlayConfirmKeyAction::Confirm)
            );
            assert_eq!(
                overlay.begin_confirm_exit(true, Duration::ZERO, cx),
                (true, Some(WorkspaceOverlayConfirmEffect::ResetSettings))
            );
            assert_eq!(
                overlay.begin_confirm_exit(true, Duration::ZERO, cx),
                (false, None)
            );
        });
    }
}
