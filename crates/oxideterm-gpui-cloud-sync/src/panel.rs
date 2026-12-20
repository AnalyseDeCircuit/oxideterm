use gpui::{
    AnyElement, App, Context, CursorStyle, Div, Entity, FontWeight, MouseButton, MouseDownEvent,
    MouseMoveEvent, Render, Rgba, SharedString, Subscription, Window, div, prelude::*, px, rgb,
    rgba, svg,
};
use oxideterm_cloud_sync::{
    AuthMode, BackendType, CloudSyncSettings, CloudSyncStatus, ConflictStrategy,
    OXIDE_APP_SETTINGS_SECTION_IDS, RawSyncScope, normalize_sync_scope,
    operation::SyncDirection,
    progress::CloudSyncProgress,
    secret_keys,
    service::CloudSyncLocalSnapshot,
    state::{CloudSyncHistoryEntry, CloudSyncPersistedState},
};
use oxideterm_gpui_settings_view::SettingsInput;
use oxideterm_gpui_ui::{
    StatusPillOptions, StatusTone,
    button::ButtonVariant,
    select::{BrowserFocusOrigin, OverlayAnchor, SelectAnchorId, browser_focus_visible},
    status_pill, status_pill_element,
    text_input::{TextInputAnchorId, TextInputView, TextInputViewport, text_input_anchor_probe},
    virtual_list::tauri_virtual_list,
};
use oxideterm_i18n::I18n;
use oxideterm_settings_model::cloud_sync_form_input_value_ref;
use oxideterm_theme::ThemeTokens;

use crate::entity::{
    CLOUD_SYNC_HISTORY_LIST_ESTIMATED_HEIGHT, CLOUD_SYNC_ROLLBACK_BACKUP_LIST_ESTIMATED_HEIGHT,
    CloudSyncUiIntent, CloudSyncWorkspaceEntity, CloudSyncWorkspaceEvent,
};
use crate::*;

use crate::runtime::CloudSyncDiffRenderData;
use std::{rc::Rc, sync::Arc};

pub use oxideterm_gpui_settings_view::cloud_sync::{
    CLOUD_SYNC_SWITCHER_ID, CloudSyncTextRenderer, SelectableTextRole, cloud_sync_tab_index,
};
use oxideterm_gpui_settings_view::cloud_sync::{CloudPage, selectable_text_id};
const CLOUD_SYNC_TW_ALPHA_50: u32 = 0x80;
const CLOUD_SYNC_SECTION_DIFF_ITEM_MIN_WIDTH: f32 = 320.0;

pub type CloudSyncInputViewport =
    Rc<dyn Fn(SettingsInput) -> (TextInputAnchorId, TextInputViewport)>;

mod causal;
mod config;
mod history;
mod preview;
mod preview_diff;
mod select_state;
mod surface;

pub use config::cloud_sync_select_anchor_id;
/// Frame-scoped, read-only UI dependencies shared by Cloud Sync virtual rows.
pub struct CloudSyncListRenderProjection {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub selectable_text: CloudSyncTextRenderer,
    pub has_background: bool,
    pub input: CloudSyncInputRenderProjection,
    pub diff: CloudSyncDiffRenderData,
    pub mono_font_family: SharedString,
    pub tab_transition_active: bool,
}

/// Contains only frame-scoped text geometry; secret text is length-preserving masked.
#[derive(Clone, Default)]
pub struct CloudSyncInputRenderProjection {
    pub focused_input: Option<SettingsInput>,
    pub active_value: Option<String>,
    pub selected_range: Option<std::ops::Range<usize>>,
    pub active_offset: Option<usize>,
    pub marked_text: Option<String>,
    pub caret_visible: bool,
}

/// Renders Cloud Sync virtual rows without retaining the workspace root.
#[derive(Clone)]
pub struct CloudSyncPageRenderer {
    pub cloud_sync: Entity<CloudSyncWorkspaceEntity>,
    pub render: std::rc::Rc<CloudSyncListRenderProjection>,
    pub input_anchors: CloudSyncInputViewport,
}

type CloudSyncFrame =
    Box<dyn Fn(&mut App) -> Option<(CloudSyncPageRenderer, Option<OverlayAnchor>)>>;
type DismissCloudSyncOverlays = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct CloudSyncPanelView {
    frame: CloudSyncFrame,
    dismiss_overlays: DismissCloudSyncOverlays,
    _sync_changed: Subscription,
}

impl CloudSyncPanelView {
    pub fn new(
        sync: &Entity<CloudSyncWorkspaceEntity>,
        frame: impl Fn(&mut App) -> Option<(CloudSyncPageRenderer, Option<OverlayAnchor>)> + 'static,
        dismiss_overlays: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let sync_changed = cx.observe(sync, |_, _, cx| cx.notify());
        Self {
            frame: Box::new(frame),
            dismiss_overlays: Rc::new(dismiss_overlays),
            _sync_changed: sync_changed,
        }
    }
}

impl Render for CloudSyncPanelView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((renderer, anchor)) = (self.frame)(cx) else {
            return div().into_any_element();
        };
        let dismiss = self.dismiss_overlays.clone();
        renderer.render_panel(anchor, move |window, cx| dismiss(window, cx), cx)
    }
}

impl std::ops::Deref for CloudSyncPageRenderer {
    type Target = CloudSyncListRenderProjection;

    fn deref(&self) -> &Self::Target {
        &self.render
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CloudSyncActionTone {
    Accent,
    Muted,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum CloudSyncTone {
    Accent,
    Success,
    Warning,
    Error,
    Muted,
}

impl CloudSyncTone {
    fn color(self, tokens: &oxideterm_theme::ThemeTokens) -> u32 {
        match self {
            Self::Accent => tokens.ui.accent,
            Self::Success => tokens.ui.success,
            Self::Warning => tokens.ui.warning,
            Self::Error => tokens.ui.error,
            Self::Muted => tokens.ui.text_muted,
        }
    }
}

fn cloud_sync_status_tone(tone: CloudSyncTone) -> StatusTone {
    match tone {
        CloudSyncTone::Accent => StatusTone::Accent,
        CloudSyncTone::Success => StatusTone::Success,
        CloudSyncTone::Warning => StatusTone::Warning,
        CloudSyncTone::Error => StatusTone::Error,
        CloudSyncTone::Muted => StatusTone::Neutral,
    }
}

fn health_tone(status: CloudSyncHealthStatus) -> CloudSyncTone {
    match status {
        CloudSyncHealthStatus::Pass => CloudSyncTone::Success,
        CloudSyncHealthStatus::Warning => CloudSyncTone::Warning,
        CloudSyncHealthStatus::Fail => CloudSyncTone::Error,
    }
}

fn local_diff_tone(status: CloudSyncLocalDiffStatus) -> CloudSyncTone {
    match status {
        CloudSyncLocalDiffStatus::Added => CloudSyncTone::Success,
        CloudSyncLocalDiffStatus::Modified => CloudSyncTone::Accent,
        CloudSyncLocalDiffStatus::Deleted => CloudSyncTone::Error,
        CloudSyncLocalDiffStatus::Unchanged | CloudSyncLocalDiffStatus::Excluded => {
            CloudSyncTone::Muted
        }
    }
}

fn remote_diff_tone(status: CloudSyncRemoteDiffStatus) -> CloudSyncTone {
    match status {
        CloudSyncRemoteDiffStatus::Creates => CloudSyncTone::Success,
        CloudSyncRemoteDiffStatus::Overwrites => CloudSyncTone::Warning,
        CloudSyncRemoteDiffStatus::RemovedByScope => CloudSyncTone::Error,
        CloudSyncRemoteDiffStatus::Unchanged | CloudSyncRemoteDiffStatus::Excluded => {
            CloudSyncTone::Muted
        }
        CloudSyncRemoteDiffStatus::Unknown => CloudSyncTone::Warning,
    }
}
