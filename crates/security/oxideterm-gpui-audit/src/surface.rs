use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
    sync::Arc,
    time::{Duration, SystemTime},
};

use gpui::{
    AnyElement, App, Context, KeyDownEvent, MouseButton, MouseDownEvent, UniformListScrollHandle,
    Window, div, prelude::*, px, rgb, rgba,
};
use oxideterm_audit::{
    AuditCategory, AuditClient, AuditError, AuditHealth, AuditOutcome, AuditQuery, AuditRecord,
    AuditService, AuditSeverity, AuditSource,
};
use oxideterm_gpui_ui::{
    SurfaceKind, SurfaceOptions, SurfacePadding,
    button::{
        ButtonOptions, ButtonRadius, ButtonSize, ButtonVariant, IconButtonOptions,
        ToolbarButtonOptions,
    },
    icons::LucideIcon,
    select::{OverlayAnchor, SelectAnchorId},
    semantic_surface,
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use zeroize::{Zeroize, Zeroizing};

use super::AuditBindings;
use super::AuditWindowRequest;

#[path = "events.rs"]
mod events;
#[path = "filters.rs"]
mod filters;
#[path = "input.rs"]
mod input;
#[path = "policy.rs"]
mod policy;
#[path = "recordings.rs"]
mod recordings;
#[path = "sessions.rs"]
mod sessions;

use input::AuditInputs;
use recordings::AuditRecordings;
use sessions::AuditSessions;

#[derive(Clone, Copy, PartialEq, Eq)]
enum AuditPage {
    Events,
    Sessions,
    Recordings,
}

const AUDIT_ROW_HEIGHT: f32 = 64.0;
const AUDIT_CATEGORIES: [Option<AuditCategory>; 13] = [
    None,
    Some(AuditCategory::Connection),
    Some(AuditCategory::Reconnect),
    Some(AuditCategory::Node),
    Some(AuditCategory::Command),
    Some(AuditCategory::File),
    Some(AuditCategory::Forward),
    Some(AuditCategory::Host),
    Some(AuditCategory::Configuration),
    Some(AuditCategory::Security),
    Some(AuditCategory::Automation),
    Some(AuditCategory::System),
    Some(AuditCategory::Audit),
];
const AUDIT_SEVERITIES: [Option<AuditSeverity>; 4] = [
    None,
    Some(AuditSeverity::Info),
    Some(AuditSeverity::Warning),
    Some(AuditSeverity::Error),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AuditFilter {
    Category,
    Severity,
    Source,
    Outcome,
    Time,
    SearchField,
    Export,
}

impl AuditFilter {
    fn anchor(self) -> SelectAnchorId {
        match self {
            Self::Category => SelectAnchorId::AuditCategory,
            Self::Severity => SelectAnchorId::AuditSeverity,
            Self::Source => SelectAnchorId::AuditSource,
            Self::Outcome => SelectAnchorId::AuditOutcome,
            Self::Time => SelectAnchorId::AuditTime,
            Self::SearchField => SelectAnchorId::AuditSearchField,
            Self::Export => SelectAnchorId::AuditExport,
        }
    }
}

enum AuditConfirmDialog {
    ClearAudit,
    EnableRecording,
    ExportDetails {
        format: oxideterm_audit::AuditExportFormat,
        query: AuditQuery,
        file_name: &'static str,
        // Redacted preview text (up to 1,000 chars); zeroized on drop when dismissed.
        preview: Zeroizing<String>,
    },
}

pub struct AuditState {
    client: Option<AuditClient>,
    records: Arc<Vec<Arc<AuditRecord>>>,
    recordings: AuditRecordings,
    view: AuditPage,
    sessions: AuditSessions,
    selected: Option<Arc<AuditRecord>>,
    query: AuditQuery,
    active_query: Option<Arc<AuditQuery>>,
    cursors: Vec<Option<i64>>,
    next_cursor: Option<i64>,
    error: Option<AuditError>,
    loading: bool,
    open_filter: Option<AuditFilter>,
    highlighted_filter: usize,
    search: Zeroizing<String>,
    search_field: usize,
    time_filter: usize,
    policy: oxideterm_audit::AuditPolicy,
    policy_draft: Option<policy::AuditPolicyDraft>,
    confirm_dialog: Option<AuditConfirmDialog>,
    settings_open: bool,
    settings_task: Option<gpui::Task<()>>,
    task: Option<gpui::Task<()>>,
    generation: u64,
    observer: Option<gpui::Task<()>>,
    observing_revisions: bool,
    last_health: Option<AuditHealth>,
    refresh_pending: bool,
    requested_health: Option<AuditHealth>,
    scroll: UniformListScrollHandle,
    // Cancel page tasks and pending view operations before stopping collection.
    _registration: Option<oxideterm_audit::AuditRegistration>,
    _service: Option<AuditService>,
}

impl AuditState {
    pub fn new(service: Result<AuditService, AuditError>) -> Self {
        let (service, client, error) = match service {
            Ok(service) => {
                let client = service.client().with_source(AuditSource::User);
                (Some(service), Some(client), None)
            }
            Err(error) => (None, None, Some(error)),
        };
        let registration = client.as_ref().map(|client| {
            oxideterm_audit::AuditContext::new(
                client.clone(),
                oxideterm_audit::AuditSource::Application,
            )
            .install()
        });
        Self {
            _registration: registration,
            _service: service,
            client,
            error,
            records: Arc::new(Vec::new()),
            recordings: AuditRecordings::default(),
            view: AuditPage::Events,
            sessions: AuditSessions::default(),
            selected: None,
            query: AuditQuery {
                latest_only: true,
                limit: 100,
                ..Default::default()
            },
            active_query: None,
            cursors: vec![None],
            next_cursor: None,
            loading: false,
            open_filter: None,
            highlighted_filter: 0,
            search: Zeroizing::default(),
            search_field: 0,
            time_filter: 0,
            policy: oxideterm_audit::AuditPolicy::default(),
            policy_draft: None,
            confirm_dialog: None,
            settings_open: false,
            settings_task: None,
            task: None,
            generation: 0,
            observer: None,
            observing_revisions: false,
            last_health: None,
            refresh_pending: false,
            requested_health: None,
            scroll: UniformListScrollHandle::new(),
        }
    }
}

#[derive(Clone)]
pub struct AuditFrame {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub has_background: bool,
}

pub struct AuditView {
    audit: AuditState,
    inputs: AuditInputs,
    pub(crate) bindings: AuditBindings,
    frame: AuditFrame,
    select_anchors: Rc<RefCell<HashMap<SelectAnchorId, OverlayAnchor>>>,
}

impl std::ops::Deref for AuditView {
    type Target = AuditFrame;

    fn deref(&self) -> &Self::Target {
        &self.frame
    }
}

impl gpui::Render for AuditView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if !self.audit.observing_revisions && (self.bindings.is_showing)(cx) {
            self.start_audit_delivery(true, cx);
        }
        if let Some(frame) = (self.bindings.frame)(cx) {
            self.frame = frame;
        }
        if self.audit.refresh_pending && !self.audit.loading && (self.bindings.is_showing)(cx) {
            self.audit.refresh_pending = false;
            let generation = self.audit.generation;
            cx.defer_in(window, move |this, _, cx| {
                if this.audit.generation == generation && (this.bindings.is_showing)(cx) {
                    this.refresh_audit(false, cx);
                }
            });
        }
        let content = self.render_audit_content(cx);
        let filter_menu = self.render_audit_filter_menu(cx);
        let confirm_dialog = self.render_audit_confirm_dialog(cx);
        div()
            .relative()
            .w_full()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .track_focus(&self.inputs.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.audit.confirm_dialog.is_some() {
                    if event.keystroke.key.eq_ignore_ascii_case("escape") {
                        this.audit.confirm_dialog = None;
                        cx.notify();
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                    return;
                }
                if this.handle_audit_filter_key(&event.keystroke.key, window, cx)
                    || this.handle_audit_input_key(event, window, cx)
                {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            }))
            .child(
                semantic_surface(
                    &self.tokens,
                    SurfaceOptions::new(SurfaceKind::Inspector)
                        .padding(SurfacePadding::None)
                        .has_background_image(self.has_background),
                )
                .w_full()
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(content),
            )
            .children(filter_menu)
            .children(confirm_dialog)
    }
}

impl AuditView {
    pub fn new(
        audit: AuditState,
        bindings: AuditBindings,
        frame: AuditFrame,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            audit,
            inputs: AuditInputs::new(cx.focus_handle()),
            bindings,
            frame,
            select_anchors: Default::default(),
        };
        view.start_audit_delivery(false, cx);
        view
    }

    pub(crate) fn dispatch(&self, request: AuditWindowRequest, cx: &mut App) {
        (self.bindings.dispatch)(request, cx);
    }

    pub fn owns_keyboard(&self, window: &Window) -> bool {
        self.audit.confirm_dialog.is_some()
            || self.audit_input_focused(window)
            || (self.audit.open_filter.is_some() && self.inputs.focus.is_focused(window))
    }

    pub fn dismiss_transients(&mut self, cx: &mut Context<Self>) {
        self.audit.confirm_dialog = None;
        self.dismiss_filter(cx);
        self.blur_input(cx);
    }

    pub(super) fn audit_has_active_filters(&self) -> bool {
        let q = &self.audit.query;
        self.audit.time_filter != 0
            || !self.audit.search.trim().is_empty()
            || q.category.is_some()
            || q.severity.is_some()
            || q.source.is_some()
            || q.outcome.is_some()
            || q.after_ms.is_some()
            || q.until_ms.is_some()
            || q.search.is_some()
            || q.protocol.is_some()
            || q.connection_id.is_some()
            || q.remote_account.is_some()
            || q.local_account.is_some()
            || q.session_id.is_some()
            || q.operation_id.is_some()
            || q.parent_id.is_some()
    }

    pub fn show_page(&mut self, cx: &mut Context<Self>) {
        self.record_audit_view();
        self.refresh_audit(true, cx);
    }

    fn toggle_settings(&mut self, cx: &mut Context<Self>) {
        self.audit.settings_open = !self.audit.settings_open;
        if !self.audit.settings_open {
            self.blur_input(cx);
        }
        cx.notify();
    }

    fn workspace_toolbar_action_button(
        &self,
        label: String,
        icon: Option<AnyElement>,
        options: ToolbarButtonOptions,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> gpui::Div {
        let height = options.height.unwrap_or(match options.button.size {
            ButtonSize::Default => self.tokens.metrics.ui_button_default_height,
            ButtonSize::Sm => self.tokens.metrics.ui_button_sm_height,
            ButtonSize::Lg => self.tokens.metrics.ui_button_lg_height,
            ButtonSize::Icon => self.tokens.metrics.ui_button_icon_size,
        });
        oxideterm_gpui_ui::button::toolbar_action_button(
            &self.tokens,
            label,
            icon,
            options,
            listener,
        )
        .when(self.tokens.is_modern_shell(), |button| {
            button.rounded(px(self.tokens.radii.modern_capsule(height)))
        })
    }

    fn render_lucide_icon(icon: LucideIcon, size: f32, color: gpui::Rgba) -> AnyElement {
        gpui::svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }

    fn start_audit_delivery(&mut self, revisions: bool, cx: &mut Context<Self>) {
        self.audit.observer = None;
        self.audit.observing_revisions = revisions;
        let Some(changes) = self
            .audit
            .client
            .as_ref()
            .map(|c| c.health_changes(revisions))
        else {
            return;
        };
        self.audit.observer = Some(cx.spawn(async move |weak, cx| {
            while changes.recv().await.is_ok() {
                // Coalesce bursts without scheduling any timer while idle.
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let _ = changes.try_recv();
                if weak
                    .update(cx, |this, cx| {
                        let Some(client) = &this.audit.client else {
                            return;
                        };
                        let health = client.health();
                        let previous = this.audit.last_health.replace(health);
                        if health.error.is_some()
                            && previous.is_none_or(|last| last.error != health.error)
                        {
                            this.dispatch(AuditWindowRequest::StorageUnavailable, cx);
                        }
                        // Compare against the query start, including writes during a slow read.
                        let dirty = this.audit.requested_health.is_none_or(|old| {
                            old.ready != health.ready
                                || old.expired != health.expired
                                || old.maintenance_revision != health.maintenance_revision
                                || match this.audit.view {
                                    AuditPage::Events => this.audit.query.category.map_or(
                                        old.revision != health.revision,
                                        |c| {
                                            old.category_revision[c as usize]
                                                != health.category_revision[c as usize]
                                        },
                                    ),
                                    AuditPage::Sessions => {
                                        old.session_revision != health.session_revision
                                    }
                                    AuditPage::Recordings => {
                                        old.recording_revision != health.recording_revision
                                    }
                                }
                        });
                        let first_page = match this.audit.view {
                            AuditPage::Events => this.audit.cursors.len() == 1,
                            AuditPage::Sessions => this.audit.sessions.cursors.len() == 1,
                            AuditPage::Recordings => {
                                this.audit.recordings.cursors.len() == 1
                                    && this.audit.recordings.player.is_none()
                            }
                        };
                        if dirty && first_page {
                            if this.audit.loading || !(this.bindings.is_showing)(cx) {
                                this.audit.refresh_pending = true;
                            } else {
                                this.refresh_audit(false, cx);
                            }
                        } else if previous.is_none_or(|old| {
                            old.error != health.error
                                || old.unrecorded != health.unrecorded
                                || old.ready != health.ready
                        }) {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        }));
    }

    fn refresh_audit(&mut self, reset: bool, cx: &mut Context<Self>) {
        self.audit.refresh_pending = false;
        if reset {
            self.audit.active_query = None;
        }
        if self.audit.view == AuditPage::Recordings {
            self.refresh_audit_recordings(reset, cx);
            return;
        }
        if self.audit.view == AuditPage::Sessions {
            self.refresh_audit_sessions(reset, cx);
            return;
        }
        if reset {
            self.audit.cursors = vec![None];
        }
        let Some(client) = self.audit.client.clone() else {
            return;
        };
        self.audit.requested_health = Some(client.health());
        self.audit.generation += 1;
        let generation = self.audit.generation;
        let before = self.audit.cursors.last().copied().flatten();
        if self
            .audit
            .active_query
            .as_deref()
            .is_none_or(|old| old.before_sequence != before || old != &self.audit.query)
        {
            let mut query = self.audit.query.clone();
            query.before_sequence = before;
            self.audit.active_query = Some(Arc::new(query));
        }
        let query = self.audit.active_query.clone().expect("active query");
        self.audit.loading = true;
        if reset {
            self.audit.selected = None;
        }
        self.audit.error = None;
        self.audit.task = Some(cx.spawn(async move |weak, cx| {
            let policy = client.policy().await;
            let result = client.query_shared(query).await;
            let _ = weak.update(cx, |this, cx| {
                if this.audit.generation != generation {
                    return;
                }
                this.audit.loading = false;
                if let Ok(policy) = policy {
                    this.audit.policy = policy;
                }
                match result {
                    Ok(page) => {
                        this.audit.records =
                            Arc::new(page.records.into_iter().map(Arc::new).collect());
                        this.audit.next_cursor = page.next_cursor;
                        if reset {
                            this.audit.scroll = UniformListScrollHandle::new();
                        }
                    }
                    Err(error) => {
                        this.audit.records = Arc::new(Vec::new());
                        this.audit.next_cursor = None;
                        this.audit.error = Some(error);
                    }
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn apply_audit_search(&mut self, cx: &mut Context<Self>) {
        let value = (!self.audit.search.trim().is_empty())
            .then(|| Zeroizing::new(self.audit.search.trim().to_string()));
        match self.audit.search_field {
            1 => self.audit.query.protocol = value.map(|s| s.to_string()),
            2 => self.audit.query.connection_id = value,
            3 => self.audit.query.remote_account = value,
            4 => self.audit.query.local_account = value,
            _ => self.audit.query.search = value,
        }
        self.refresh_audit(true, cx);
    }

    fn save_audit_policy(&mut self, policy: oxideterm_audit::AuditPolicy, cx: &mut Context<Self>) {
        if self.audit.settings_task.is_some() {
            return;
        }
        let Some(client) = self.audit.client.clone() else {
            return;
        };
        self.audit.open_filter = None;
        self.audit.settings_task = Some(cx.spawn(async move |weak, cx| {
            let result = client.set_policy(policy).await;
            let _ = weak.update(cx, |this, cx| {
                this.audit.settings_task = None;
                match result {
                    Ok(()) => {
                        this.audit.policy = policy;
                        if this
                            .audit
                            .policy_draft
                            .as_ref()
                            .is_some_and(|draft| draft.apply(policy) == Some(policy))
                        {
                            this.audit.policy_draft = None;
                        }
                        this.refresh_audit(true, cx);
                    }
                    Err(error) => {
                        this.audit.error = Some(error);
                        cx.notify();
                    }
                }
            });
        }));
        cx.notify();
    }

    fn clear_audit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.audit.client.is_none() || self.audit.settings_task.is_some() {
            return;
        }
        self.audit.open_filter = None;
        self.audit.confirm_dialog = Some(AuditConfirmDialog::ClearAudit);
        window.focus(&self.inputs.focus, cx);
        cx.notify();
    }

    fn execute_clear_audit(&mut self, cx: &mut Context<Self>) {
        let Some(client) = self.audit.client.clone() else {
            return;
        };
        if self.audit.settings_task.is_some() {
            return;
        }
        self.audit.settings_task = Some(cx.spawn(async move |weak, cx| {
            let before = chrono::Utc::now().timestamp_millis();
            let result = client.clear_before(before).await;
            let _ = weak.update(cx, |this, cx| {
                this.audit.settings_task = None;
                if let Err(error) = result {
                    this.audit.error = Some(error);
                } else {
                    this.refresh_audit(true, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    pub fn show_notification_events(
        &mut self,
        connection_id: Option<String>,
        category: Option<AuditCategory>,
        created_at: SystemTime,
        cx: &mut Context<Self>,
    ) {
        self.stop_audit_recording_playback();
        self.dismiss_filter(cx);
        self.audit.view = AuditPage::Events;
        self.audit.policy_draft = None;
        self.blur_input(cx);
        self.audit.query = AuditQuery {
            latest_only: true,
            limit: 100,
            connection_id: connection_id.map(Zeroizing::new),
            category,
            after_ms: created_at
                .duration_since(SystemTime::UNIX_EPOCH)
                .ok()
                .map(|time| (time.as_millis().min(i64::MAX as u128) as i64).saturating_sub(60_000)),
            ..Default::default()
        };
        self.audit.search.zeroize();
    }

    fn record_audit_view(&self) {
        if let Some(client) = &self.audit.client {
            oxideterm_audit::AuditContext::new(client.clone(), AuditSource::User).observe(
                AuditCategory::Audit,
                "audit_view",
                None,
                AuditOutcome::Succeeded,
                oxideterm_audit::AuditEvidence::Lifecycle,
                oxideterm_audit::AuditAuthorization::NotRequired,
            );
        }
    }

    fn export_audit(
        &mut self,
        format: oxideterm_audit::AuditExportFormat,
        include_details: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.audit.client.is_none() {
            return;
        }
        let mut query = self.audit.query.clone();
        query.before_sequence = None;
        let name = match format {
            oxideterm_audit::AuditExportFormat::Json => "oxideterm-audit.json",
            oxideterm_audit::AuditExportFormat::Csv => "oxideterm-audit.csv",
        };
        if include_details {
            let sample = Zeroizing::new(
                self.audit
                    .selected
                    .as_ref()
                    .or_else(|| self.audit.records.first())
                    .map(|record| {
                        format!(
                            "{}\n{}\n{}",
                            audit_text(&self.i18n, &record.details.title),
                            record
                                .details
                                .target
                                .as_deref()
                                .map(|v| v.as_str())
                                .unwrap_or_default(),
                            record
                                .details
                                .detail
                                .as_deref()
                                .map(|v| v.as_str())
                                .unwrap_or_default()
                        )
                    })
                    .unwrap_or_default(),
            );
            let redacted = oxideterm_audit::redact(&sample);
            let preview = Zeroizing::new(redacted.chars().take(1000).collect::<String>());
            self.audit.open_filter = None;
            self.audit.confirm_dialog = Some(AuditConfirmDialog::ExportDetails {
                format,
                query,
                file_name: name,
                preview,
            });
            window.focus(&self.inputs.focus, cx);
            cx.notify();
            return;
        }
        self.execute_export_audit(format, query, name, false, cx);
    }

    fn execute_export_audit(
        &mut self,
        format: oxideterm_audit::AuditExportFormat,
        query: AuditQuery,
        name: &'static str,
        include_details: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.audit.client.clone() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let Ok(save) = weak.update(cx, |view, cx| (view.bindings.save_export)(name, cx)) else {
                return;
            };
            let Some(path) = save.await else {
                return;
            };
            let result = client.export(query, path, format, include_details).await;
            let _ = weak.update(cx, |this, cx| {
                this.dispatch(
                    AuditWindowRequest::Notice {
                        title: this.i18n.t(if result.is_ok() {
                            "event_log.audit.export_success"
                        } else {
                            "event_log.audit.export_failed"
                        }),
                        description: matches!(result, Err(AuditError::ExportLimit))
                            .then(|| this.i18n.t("event_log.audit.export_limit")),
                        success: result.is_ok(),
                    },
                    cx,
                );
            });
        })
        .detach();
    }

    fn confirm_audit_dialog(&mut self, cx: &mut Context<Self>) {
        let Some(dialog) = self.audit.confirm_dialog.take() else {
            return;
        };
        match dialog {
            AuditConfirmDialog::ClearAudit => self.execute_clear_audit(cx),
            AuditConfirmDialog::EnableRecording => {
                let mut policy = self.audit.policy;
                policy.record_output = true;
                self.save_audit_policy(policy, cx);
            }
            AuditConfirmDialog::ExportDetails {
                format,
                query,
                file_name,
                ..
            } => self.execute_export_audit(format, query, file_name, true, cx),
        }
    }

    fn render_audit_confirm_dialog(&self, cx: &Context<Self>) -> Option<AnyElement> {
        use oxideterm_gpui_ui::{
            modal::{
                TAURI_POPOVER_LAYER_PRIORITY, dialog_content, dialog_footer, dialog_header,
                dialog_title, dismissible_dialog_backdrop, overlay_content_boundary,
            },
            scroll::ScrollableElement,
        };
        let dialog = self.audit.confirm_dialog.as_ref()?;
        let theme = self.tokens.ui;
        let (title, confirm_label, destructive, icon_color, body_content) = match dialog {
            AuditConfirmDialog::ClearAudit => (
                self.i18n.t("event_log.clear"),
                self.i18n.t("event_log.clear"),
                true,
                theme.error,
                div()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .line_height(px(self.tokens.metrics.ui_text_sm * 1.45))
                    .text_color(rgb(theme.text))
                    .child(self.i18n.t("event_log.audit.clear_confirm"))
                    .into_any_element(),
            ),
            AuditConfirmDialog::EnableRecording => (
                self.i18n.t("event_log.recordings.enable"),
                self.i18n.t("event_log.recordings.enable"),
                false,
                theme.warning,
                div()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .line_height(px(self.tokens.metrics.ui_text_sm * 1.45))
                    .text_color(rgb(theme.text))
                    .child(self.i18n.t("event_log.recordings.consent"))
                    .into_any_element(),
            ),
            AuditConfirmDialog::ExportDetails { preview, .. } => {
                let template = self.i18n.t("event_log.audit.export_details_confirm");
                let (lead, tail) = match template.split_once("{{preview}}") {
                    Some((before, after)) => (before.trim().to_string(), after.trim().to_string()),
                    None => (template, String::new()),
                };
                let preview_text = preview.trim().to_string();
                (
                    self.i18n.t("event_log.audit.export_details"),
                    self.i18n.t("event_log.audit.export_details"),
                    false,
                    theme.warning,
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(10.0))
                        .when(!lead.is_empty(), |col| {
                            col.child(
                                div()
                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                    .line_height(px(self.tokens.metrics.ui_text_sm * 1.45))
                                    .text_color(rgb(theme.text))
                                    .child(lead),
                            )
                        })
                        .when(!preview_text.is_empty(), |col| {
                            let modern = self.tokens.is_modern_shell();
                            col.child(
                                div()
                                    .w_full()
                                    .max_h(px(220.0))
                                    .rounded(px(if modern {
                                        self.tokens.radii.modern_scaled(8.0, 12.0)
                                    } else {
                                        self.tokens.radii.md
                                    }))
                                    .border_1()
                                    .border_color(if modern {
                                        oxideterm_gpui_ui::control_border_color(&self.tokens)
                                    } else {
                                        rgb(theme.border)
                                    })
                                    .bg(if modern {
                                        oxideterm_gpui_ui::control_field_fill_color(&self.tokens)
                                    } else {
                                        rgb(theme.bg_sunken)
                                    })
                                    .p(px(10.0))
                                    .font_family(self.tokens.metrics.markdown_code_font_family)
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .line_height(px(self.tokens.metrics.ui_text_xs * 1.5))
                                    .text_color(rgb(theme.text_secondary))
                                    .overflow_y_scrollbar()
                                    .id("audit-export-preview-scroll")
                                    .stop_scroll_propagation()
                                    .child(preview_text),
                            )
                        })
                        .when(!tail.is_empty(), |col| {
                            col.child(
                                div()
                                    .text_size(px(self.tokens.metrics.ui_text_xs))
                                    .line_height(px(self.tokens.metrics.ui_text_xs * 1.45))
                                    .text_color(rgb(theme.text_muted))
                                    .child(tail),
                            )
                        })
                        .into_any_element(),
                )
            }
        };

        let card = dialog_content(&self.tokens)
            .w(px(520.0))
            .max_w(gpui::relative(0.92))
            .max_h(gpui::relative(0.82))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                dialog_header(&self.tokens).child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.0))
                        .child(Self::render_lucide_icon(
                            LucideIcon::AlertTriangle,
                            16.0,
                            rgb(icon_color),
                        ))
                        .child(dialog_title(&self.tokens, title)),
                ),
            )
            .child(
                div()
                    .w_full()
                    .max_h(px(360.0))
                    .px(px(self.tokens.metrics.modal_body_padding))
                    .py(px(14.0))
                    .overflow_y_scrollbar()
                    .id("audit-confirm-body-scroll")
                    .stop_scroll_propagation()
                    .child(body_content),
            )
            .child(
                dialog_footer(&self.tokens)
                    .child(self.workspace_toolbar_action_button(
                        self.i18n.t("common.actions.cancel"),
                        None,
                        ToolbarButtonOptions {
                            button: ButtonOptions {
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Default,
                                radius: ButtonRadius::Md,
                                disabled: false,
                            },
                            ..ToolbarButtonOptions::default()
                        },
                        cx.listener(|this, _, _, cx| {
                            this.audit.confirm_dialog = None;
                            cx.notify();
                            cx.stop_propagation();
                        }),
                    ))
                    .child(self.workspace_toolbar_action_button(
                        confirm_label,
                        None,
                        ToolbarButtonOptions {
                            button: ButtonOptions {
                                variant: if destructive {
                                    ButtonVariant::Destructive
                                } else {
                                    ButtonVariant::Default
                                },
                                size: ButtonSize::Default,
                                radius: ButtonRadius::Md,
                                disabled: false,
                            },
                            ..ToolbarButtonOptions::default()
                        },
                        cx.listener(|this, _, _, cx| {
                            this.confirm_audit_dialog(cx);
                            cx.stop_propagation();
                        }),
                    )),
            );

        let modal = dismissible_dialog_backdrop()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.audit.confirm_dialog = None;
                    cx.notify();
                    cx.stop_propagation();
                }),
            )
            .child(oxideterm_gpui_ui::modal::dialog_enter(
                &self.tokens,
                "audit-confirm-dialog",
                overlay_content_boundary(card),
            ));

        Some(
            gpui::deferred(modal)
                .with_priority(TAURI_POPOVER_LAYER_PRIORITY)
                .into_any_element(),
        )
    }

    fn audit_icon_button(
        &self,
        icon: LucideIcon,
        label_key: &str,
        disabled: bool,
        action: impl Fn(&mut Self, &MouseDownEvent, &mut Window, &mut Context<Self>) + 'static,
        cx: &Context<Self>,
    ) -> AnyElement {
        let tokens = self.tokens;
        let modern = tokens.is_modern_shell();
        let label = self.i18n.t(label_key);
        oxideterm_gpui_ui::button::icon_button(
            &tokens,
            Self::render_lucide_icon(icon, 15.0, rgb(tokens.ui.text_muted)),
            IconButtonOptions {
                disabled,
                hover_background: Some(if modern {
                    oxideterm_gpui_ui::control_soft_hover_color(&tokens)
                } else {
                    rgb(tokens.ui.bg_hover)
                }),
                ..IconButtonOptions::opaque_toolbar(28.0, ButtonRadius::Sm)
            },
        )
        .when(modern, |button| {
            button.rounded(px(tokens.radii.modern_scaled(6.0, 10.0)))
        })
        .id((gpui::ElementId::from("audit-action"), label_key.to_owned()))
        .aria_label(label.clone())
        .flex_none()
        .tooltip(move |_, cx| {
            oxideterm_gpui_ui::tooltip::tooltip_view(tokens, label.clone(), None, cx)
        })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |view, event, window, cx| {
                if !disabled {
                    action(view, event, window, cx);
                }
                cx.stop_propagation();
            }),
        )
        .into_any_element()
    }

    fn render_audit_toggle(&self, cx: &Context<Self>) -> AnyElement {
        oxideterm_gpui_ui::checkbox::checkbox(
            &self.tokens,
            "audit-enabled",
            self.i18n.t(if self.audit.policy.enabled {
                "event_log.audit.enabled_status"
            } else {
                "event_log.audit.enabled"
            }),
            self.audit.policy.enabled,
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                if this.audit.settings_task.is_none()
                    && !this.audit.loading
                    && this.audit.client.is_some()
                {
                    let mut policy = this.audit.policy;
                    policy.enabled = !policy.enabled;
                    this.save_audit_policy(policy, cx);
                }
                cx.stop_propagation();
            }),
        )
        .into_any_element()
    }

    fn render_audit_disabled_hint(&self) -> Option<AnyElement> {
        (!self.audit.policy.enabled).then(|| {
            div()
                .flex_none()
                .px_3()
                .py_2()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .text_color(rgb(self.tokens.ui.text_muted))
                .child(self.i18n.t("event_log.audit.disabled_hint"))
                .into_any_element()
        })
    }
}

fn audit_time(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|time| {
            time.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H:%M:%S")
                .to_string()
        })
        .unwrap_or_default()
}

fn audit_text(i18n: &I18n, raw: &str) -> String {
    if !raw.starts_with("event_log.") {
        return raw.to_string();
    }
    let (key, count) = raw
        .split_once(':')
        .map(|(key, value)| (key, value.parse::<usize>().ok()))
        .unwrap_or((raw, None));
    let translated = i18n.t(key);
    match count {
        Some(count) => translated.replace("{{count}}", &count.to_string()),
        None => translated,
    }
}
