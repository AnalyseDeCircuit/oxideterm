//! Notification presentation; the host owns delivery, storage and action targets.
use gpui::{
    AnyElement, App, Context, Corner, FocusHandle, KeyDownEvent, MouseButton, MouseDownEvent,
    ScrollHandle, Window, anchored, deferred, div, prelude::*, px, rgb, rgba, svg,
};
use oxideterm_gpui_ui::{
    SurfaceKind, SurfaceOptions, SurfacePadding,
    icons::LucideIcon,
    segmented_control, segmented_control_item_content,
    select::{
        OpenSelectKey, open_select_key, select_option_action, select_option_highlighted,
        select_overlay_popup_with_max_height,
    },
    semantic_surface,
    virtual_list::*,
};
use oxideterm_i18n::I18n;
use oxideterm_notification_center::*;
use oxideterm_theme::ThemeTokens;
use std::{rc::Rc, sync::Arc};
pub const NOTIFICATION_CENTER_SWITCHER_ID: &str = "notification-center-tab-bar";
const ACTIVITY_TOOLBAR_BUTTON_SIZE: f32 = 28.0;
const ACTIVITY_TOOLBAR_ICON_SIZE: f32 = 15.0;
const ACTIVITY_TOOLBAR_GROUP_PADDING: f32 = 2.0;
const ACTIVITY_EMPTY_STATE_ICON_SIZE: f32 = 20.0;
const ACTIVITY_TOOLBAR_ACTIVE_BACKGROUND_ALPHA: u32 = 0x1f;
const ACTIVITY_TOOLBAR_ACTIVE_BORDER_ALPHA: u32 = 0x52;
const NOTIFICATION_CENTER_TAB_BAR_WIDTH: f32 = 300.0; // Two localized view labels share the compact page-header switcher.
const NOTIFICATION_SIDEBAR_ROW_HEIGHT_ESTIMATE: f32 = 72.;
const NOTIFICATION_SIDEBAR_VIRTUAL_OVERSCAN: usize = 10;
#[derive(Clone, Copy)]
pub enum NotificationRequest {
    SelectView(ActivityView),
    MarkRead(u64),
    MarkAllRead,
    ToggleDnd,
    CycleStatus,
    SetSeverity(NotificationSeverityFilter),
    SetKind(NotificationKindFilter),
    Clear,
    Dismiss(u64),
    InvokeAction(u64),
}

const SEVERITY_FILTERS: [NotificationSeverityFilter; 5] = [
    NotificationSeverityFilter::All,
    NotificationSeverityFilter::Critical,
    NotificationSeverityFilter::Error,
    NotificationSeverityFilter::Warning,
    NotificationSeverityFilter::Info,
];

const KIND_FILTERS: [NotificationKindFilter; 8] = [
    NotificationKindFilter::All,
    NotificationKindFilter::Connection,
    NotificationKindFilter::Security,
    NotificationKindFilter::Transfer,
    NotificationKindFilter::Update,
    NotificationKindFilter::Health,
    NotificationKindFilter::Plugin,
    NotificationKindFilter::Agent,
];

#[derive(Clone, Copy, Eq, PartialEq)]
enum NotificationFilterMenu {
    Severity,
    Kind,
}

struct OpenFilterMenu {
    kind: NotificationFilterMenu,
    focus: FocusHandle,
    previous_focus: Option<FocusHandle>,
    highlighted: usize,
    scroll: ScrollHandle,
}
#[derive(Clone)]
pub enum NotificationActions {
    Audit,
    Objects(Rc<dyn Fn(u64) -> bool>),
}

impl NotificationActions {
    fn label(&self, entry: &NotificationEntry) -> Option<&'static str> {
        match self {
            Self::Audit
                if entry.kind == NotificationKind::Security
                    || matches!(
                        entry.severity,
                        NotificationSeverity::Error | NotificationSeverity::Critical
                    ) =>
            {
                Some("event_log.actions.audit_view")
            }
            Self::Audit => None,
            Self::Objects(has_target) => {
                has_target(entry.id).then_some("event_log.actions.show_target")
            }
        }
    }
}

#[derive(Clone)]
pub struct NotificationFrame {
    pub tokens: ThemeTokens,
    pub i18n: I18n,
    pub notifications: NotificationSnapshot,
    pub active_view: ActivityView,
    pub has_background: bool,
    pub transition: bool,
    pub actions: NotificationActions,
    pub request: Rc<dyn Fn(NotificationRequest, &mut Window, &mut App)>,
}
pub struct NotificationCenter {
    list: gpui::ListState,
    cache: VirtualListSignatureCache,
    visible: Option<Arc<Vec<usize>>>,
    frame: Rc<NotificationFrame>,
    audit: Option<gpui::AnyView>,
    open_menu: Option<OpenFilterMenu>,
}
impl NotificationCenter {
    pub fn new(frame: NotificationFrame, audit: Option<gpui::AnyView>) -> Self {
        Self {
            frame: Rc::new(frame),
            audit,
            list: tauri_virtual_list_state(
                0,
                gpui::ListAlignment::Top,
                TauriVirtualListSpec::new(
                    px(NOTIFICATION_SIDEBAR_ROW_HEIGHT_ESTIMATE),
                    NOTIFICATION_SIDEBAR_VIRTUAL_OVERSCAN,
                ),
            ),
            cache: Default::default(),
            visible: None,
            open_menu: None,
        }
    }
    pub fn update_frame(&mut self, frame: NotificationFrame, cx: &mut Context<Self>) {
        if !Arc::ptr_eq(
            &self.frame.notifications.entries,
            &frame.notifications.entries,
        ) || self.frame.notifications.filter != frame.notifications.filter
        {
            self.visible = None;
        }
        if frame.active_view != ActivityView::Notifications {
            self.open_menu = None;
        }
        self.frame = Rc::new(frame);
        cx.notify();
    }

    fn filter_option_count(kind: NotificationFilterMenu) -> usize {
        match kind {
            NotificationFilterMenu::Severity => SEVERITY_FILTERS.len(),
            NotificationFilterMenu::Kind => KIND_FILTERS.len(),
        }
    }

    fn selected_filter_index(&self, kind: NotificationFilterMenu) -> usize {
        match kind {
            NotificationFilterMenu::Severity => SEVERITY_FILTERS
                .iter()
                .position(|&item| item == self.frame.notifications.filter.severity)
                .unwrap_or(0),
            NotificationFilterMenu::Kind => KIND_FILTERS
                .iter()
                .position(|&item| item == self.frame.notifications.filter.kind)
                .unwrap_or(0),
        }
    }

    fn open_filter_menu(
        &mut self,
        kind: NotificationFilterMenu,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = cx.focus_handle();
        let selected = self.selected_filter_index(kind);
        self.open_menu = Some(OpenFilterMenu {
            kind,
            focus: focus.clone(),
            previous_focus: window.focused(cx),
            highlighted: selected,
            scroll: ScrollHandle::new(),
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    fn close_filter_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.open_menu.take() {
            if menu.focus.is_focused(window) {
                if let Some(previous) = menu.previous_focus {
                    window.focus(&previous, cx);
                } else {
                    window.blur(cx);
                }
            }
            cx.notify();
        }
    }

    fn apply_filter_option(
        &mut self,
        kind: NotificationFilterMenu,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_filter_menu(window, cx);
        let request = match kind {
            NotificationFilterMenu::Severity => SEVERITY_FILTERS
                .get(index)
                .copied()
                .map(NotificationRequest::SetSeverity),
            NotificationFilterMenu::Kind => KIND_FILTERS
                .get(index)
                .copied()
                .map(NotificationRequest::SetKind),
        };
        if let Some(request) = request {
            (self.frame.request)(request, window, cx);
        }
    }

    fn on_filter_menu_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(menu) = &mut self.open_menu else {
            return;
        };
        let kind = menu.kind;
        match open_select_key(
            &event.keystroke.key,
            menu.highlighted,
            Self::filter_option_count(kind),
        ) {
            Some(OpenSelectKey::Dismiss) => self.close_filter_menu(window, cx),
            Some(OpenSelectKey::Highlight(index)) => {
                menu.highlighted = index;
                menu.scroll.scroll_to_item(index);
                cx.notify();
            }
            Some(OpenSelectKey::Activate(index)) => {
                self.apply_filter_option(kind, index, window, cx);
            }
            None => return,
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    fn render_filter_dropdown(
        &self,
        id: &'static str,
        kind: NotificationFilterMenu,
        label: String,
        tooltip: String,
        active: bool,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let tokens = self.frame.tokens;
        let theme = tokens.ui;
        let modern = tokens.is_modern_shell();
        let is_open = self
            .open_menu
            .as_ref()
            .is_some_and(|menu| menu.kind == kind);
        let highlighted_trigger = active || is_open;
        let bg = if highlighted_trigger {
            rgba((theme.accent << 8) | ACTIVITY_TOOLBAR_ACTIVE_BACKGROUND_ALPHA)
        } else if modern {
            oxideterm_gpui_ui::control_soft_fill_color(&tokens)
        } else {
            rgba(0x00000000)
        };
        let border = if highlighted_trigger {
            rgba((theme.accent << 8) | ACTIVITY_TOOLBAR_ACTIVE_BORDER_ALPHA)
        } else if modern {
            oxideterm_gpui_ui::control_border_color(&tokens)
        } else {
            rgb(theme.border)
        };
        let text_color = if highlighted_trigger {
            rgb(theme.accent)
        } else {
            rgb(theme.text)
        };
        let chevron_color = if highlighted_trigger {
            rgb(theme.accent)
        } else {
            rgb(theme.text_muted)
        };
        let hover_bg = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&tokens)
        } else {
            rgb(theme.bg_hover)
        };
        let radius = if modern {
            tokens.radii.modern_capsule(ACTIVITY_TOOLBAR_BUTTON_SIZE)
        } else {
            tokens.radii.sm
        };
        let trigger = div()
            .id(id)
            .aria_label(tooltip.clone())
            .flex_none()
            .h(px(ACTIVITY_TOOLBAR_BUTTON_SIZE))
            .pl(px(10.0))
            .pr(px(8.0))
            .rounded(px(radius))
            .border_1()
            .border_color(border)
            .bg(bg)
            .flex()
            .items_center()
            .gap(px(5.0))
            .whitespace_nowrap()
            .text_size(px(tokens.metrics.ui_text_xs))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(text_color)
            .cursor_pointer()
            .hover(move |button| button.bg(hover_bg))
            .child(label)
            .child(NotificationFrame::render_lucide_icon(
                LucideIcon::ChevronDown,
                13.0,
                chevron_color,
            ))
            .when(!is_open, |button| {
                button.tooltip(move |_, cx| {
                    oxideterm_gpui_ui::tooltip::tooltip_view(tokens, tooltip.clone(), None, cx)
                })
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    // When already open, the popup's `on_mouse_down_out` has already
                    // dismissed it on this press; avoid immediately reopening it.
                    if !is_open {
                        this.open_filter_menu(kind, window, cx);
                    }
                    cx.stop_propagation();
                }),
            );

        let popup = self
            .open_menu
            .as_ref()
            .filter(|menu| menu.kind == kind)
            .map(|menu| {
                let max_height = (f32::from(window.viewport_size().height) - 16.0)
                    .min(tokens.metrics.ui_select_max_height);
                let mut popup = select_overlay_popup_with_max_height(&tokens, 184.0, max_height)
                    .id(("notification-filter-popup", kind as usize))
                    .occlude()
                    .track_focus(&menu.focus)
                    .track_scroll(&menu.scroll)
                    .on_key_down(cx.listener(Self::on_filter_menu_key_down))
                    .on_mouse_down_out(cx.listener(|this, _, window, cx| {
                        this.close_filter_menu(window, cx);
                    }));
                let selected_index = self.selected_filter_index(kind);
                for index in 0..Self::filter_option_count(kind) {
                    let option_label = match kind {
                        NotificationFilterMenu::Severity => {
                            self.frame.severity_label(SEVERITY_FILTERS[index])
                        }
                        NotificationFilterMenu::Kind => self.frame.kind_label(KIND_FILTERS[index]),
                    };
                    popup = popup.child(select_option_action(
                        select_option_highlighted(
                            &tokens,
                            option_label,
                            index == selected_index,
                            index == menu.highlighted,
                        ),
                        false,
                        false,
                        cx.listener(move |this, _, window, cx| {
                            this.apply_filter_option(kind, index, window, cx);
                            cx.stop_propagation();
                        }),
                    ));
                }
                div()
                    .absolute()
                    .left_0()
                    .top(px(ACTIVITY_TOOLBAR_BUTTON_SIZE + 4.0))
                    .child(deferred(
                        anchored()
                            .anchor(Corner::TopLeft)
                            .snap_to_window_with_margin(px(8.0))
                            .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                                &tokens,
                                ("notification-filter-menu", kind as usize),
                                div().child(popup),
                                -6.0,
                                gpui::point(0.0, 0.0),
                            )),
                    ))
            });

        div()
            .relative()
            .flex_none()
            .child(trigger)
            .children(popup)
            .into_any_element()
    }
}
impl Render for NotificationCenter {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let list = if self.frame.active_view == ActivityView::Notifications {
            let severity_active =
                self.frame.notifications.filter.severity != NotificationSeverityFilter::All;
            let severity_value = self
                .frame
                .severity_label(self.frame.notifications.filter.severity);
            let severity_trigger = self.render_filter_dropdown(
                "notification-toolbar-severity",
                NotificationFilterMenu::Severity,
                format!(
                    "{} · {}",
                    self.frame.i18n.t("event_log.audit.severity"),
                    severity_value
                ),
                format!(
                    "{}: {}",
                    self.frame.i18n.t("event_log.filter_severity"),
                    severity_value
                ),
                severity_active,
                window,
                cx,
            );
            let kind_active = self.frame.notifications.filter.kind != NotificationKindFilter::All;
            let kind_value = self.frame.kind_label(self.frame.notifications.filter.kind);
            let kind_trigger = self.render_filter_dropdown(
                "notification-toolbar-kind",
                NotificationFilterMenu::Kind,
                format!(
                    "{} · {}",
                    self.frame.i18n.t("event_log.audit.category"),
                    kind_value
                ),
                format!(
                    "{}: {}",
                    self.frame.i18n.t("event_log.filter_category"),
                    kind_value
                ),
                kind_active,
                window,
                cx,
            );
            self.frame.content(
                &self.list,
                &mut self.cache,
                &mut self.visible,
                severity_trigger,
                kind_trigger,
            )
        } else {
            div().into_any_element()
        };
        self.frame
            .page(list, self.audit.clone().map(|view| view.into_any_element()))
    }
}
impl NotificationFrame {
    fn listener(
        &self,
        event: NotificationRequest,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + use<> {
        let request = self.request.clone();
        move |_, window, cx| {
            request(event, window, cx);
            cx.stop_propagation();
        }
    }
    fn render_lucide_icon(icon: LucideIcon, size: f32, color: gpui::Rgba) -> AnyElement {
        svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }
    fn page(self: &Rc<Self>, list: AnyElement, audit: Option<AnyElement>) -> AnyElement {
        let theme = self.tokens.ui;
        let has_background = self.has_background;
        let page_padding = self.tokens.metrics.settings_content_padding;
        let page_gap = self.tokens.metrics.settings_page_gap;
        let content_max_width = self.tokens.metrics.settings_content_max_width;
        let modern = self.tokens.is_modern_shell();
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .flex()
            .flex_col()
            .p(px(page_padding))
            .bg(if has_background {
                rgba(0x00000000)
            } else {
                rgb(theme.bg)
            })
            .child(
                // Match the shared settings reading measure (1280px) on wide viewports.
                div()
                    .w_full()
                    .flex_1()
                    .min_h(px(0.0))
                    .max_w(px(content_max_width))
                    .mx_auto()
                    .flex()
                    .flex_col()
                    .gap(px(page_gap))
                    .child(oxideterm_gpui_ui::page_header(
                        &self.tokens,
                        self.i18n.t("event_log.audit.center_title"),
                        Some(self.i18n.t("event_log.center_description")),
                        audit
                            .is_some()
                            .then(|| self.render_notification_center_tab_bar(has_background)),
                    ))
                    .child(div().w_full().h(px(1.0)).bg(if modern {
                        oxideterm_gpui_ui::hairline_divider_color(&self.tokens, has_background)
                    } else {
                        rgb(theme.border)
                    }))
                    .child(match self.active_view {
                        ActivityView::EventLog => audit.unwrap_or_else(|| div().into_any_element()),
                        ActivityView::Notifications => semantic_surface(
                            &self.tokens,
                            SurfaceOptions::new(SurfaceKind::Inspector)
                                .padding(SurfacePadding::None)
                                .has_background_image(has_background),
                        )
                        .w_full()
                        .flex_1()
                        .min_h(px(0.0))
                        .flex()
                        .flex_col()
                        .overflow_hidden()
                        .child(list)
                        .into_any_element(),
                    }),
            )
            .into_any_element()
    }

    fn render_notification_center_tab_bar(&self, has_background: bool) -> AnyElement {
        let notification_count = if self.notifications.dnd_enabled {
            0
        } else {
            self.notifications.unread_count
        };
        let notifications_label = self.i18n.t("event_log.audit.notifications");
        let audit_label = self.i18n.t("event_log.audit.title");
        let notifications_badge = (notification_count > 0).then(|| notification_count.to_string());
        let tab_bar_width = oxideterm_gpui_ui::estimate_segmented_control_width(
            &self.tokens,
            NOTIFICATION_CENTER_TAB_BAR_WIDTH,
            480.0,
            true,
            [
                (notifications_label.as_str(), notifications_badge.as_deref()),
                (audit_label.as_str(), None),
            ],
        );
        let items = vec![
            self.render_notification_center_tab(
                ActivityView::Notifications,
                LucideIcon::Bell,
                notifications_label,
                notification_count,
                !self.notifications.dnd_enabled && self.notifications.unread_critical_count > 0,
            ),
            self.render_notification_center_tab(
                ActivityView::EventLog,
                LucideIcon::History,
                audit_label,
                0,
                false,
            ),
        ];
        let active_index = notification_center_view_index(self.active_view);
        let user_transition_active = self.transition;
        // The opposite view is valid transition history only while a user
        // click token is active; restored state and remounts render settled.
        let previous_index = if user_transition_active {
            1usize.saturating_sub(active_index)
        } else {
            active_index
        };
        segmented_control(
            &self.tokens,
            NOTIFICATION_CENTER_SWITCHER_ID,
            oxideterm_gpui_ui::SegmentedControlOptions::new(active_index, previous_index, 2)
                .user_transition_active(user_transition_active)
                .has_background_image(has_background)
                .compact(tab_bar_width),
            items,
        )
        .into_any_element()
    }

    fn render_notification_center_tab(
        &self,
        view: ActivityView,
        icon: LucideIcon,
        label: String,
        badge_count: u32,
        badge_error: bool,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let active = self.active_view == view;
        let content = div()
            .w_full()
            .py(px(2.0))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(7.0))
            .child(Self::render_lucide_icon(
                icon,
                16.0,
                rgb(if active {
                    theme.accent
                } else {
                    theme.text_muted
                }),
            ))
            .child(label)
            .when(badge_count > 0, |content| {
                content.child(
                    div()
                        .min_w(px(18.0))
                        .h(px(18.0))
                        .px(px(5.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(rgba(
                            (if badge_error {
                                theme.error
                            } else {
                                theme.accent
                            } << 8)
                                | 0x26,
                        ))
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(if badge_error {
                            theme.error
                        } else {
                            theme.accent
                        }))
                        .child(if badge_count > 99 {
                            "99+".to_string()
                        } else {
                            badge_count.to_string()
                        }),
                )
            });
        segmented_control_item_content(&self.tokens, active, content.into_any_element())
            .font_weight(gpui::FontWeight::MEDIUM)
            .on_mouse_down(
                MouseButton::Left,
                self.listener(NotificationRequest::SelectView(view)),
            )
            .into_any_element()
    }
    fn severity_label(&self, severity: NotificationSeverityFilter) -> String {
        self.i18n.t(match severity {
            NotificationSeverityFilter::All => "event_log.all",
            NotificationSeverityFilter::Info => "event_log.severity.info",
            NotificationSeverityFilter::Warning => "event_log.severity.warn",
            NotificationSeverityFilter::Error => "event_log.severity.error",
            NotificationSeverityFilter::Critical => "event_log.severity.critical",
        })
    }

    fn kind_label(&self, kind: NotificationKindFilter) -> String {
        self.i18n.t(match kind {
            NotificationKindFilter::All => "event_log.all",
            NotificationKindFilter::Connection => "event_log.category.connection",
            NotificationKindFilter::Security => "event_log.category.security",
            NotificationKindFilter::Transfer => "event_log.category.file",
            NotificationKindFilter::Update => "event_log.notification_kind.update",
            NotificationKindFilter::Health => "event_log.notification_kind.health",
            NotificationKindFilter::Plugin => "event_log.notification_kind.plugin",
            NotificationKindFilter::Agent => "event_log.notification_kind.agent",
        })
    }

    fn content(
        self: &Rc<Self>,
        state: &gpui::ListState,
        cache: &mut VirtualListSignatureCache,
        visible: &mut Option<Arc<Vec<usize>>>,
        severity_trigger: AnyElement,
        kind_trigger: AnyElement,
    ) -> AnyElement {
        let notification_spec = TauriVirtualListSpec::new(
            px(NOTIFICATION_SIDEBAR_ROW_HEIGHT_ESTIMATE),
            NOTIFICATION_SIDEBAR_VIRTUAL_OVERSCAN,
        );
        let notification_rows = visible
            .get_or_insert_with(|| {
                let mut indices = Vec::new();
                let mut signatures = Vec::new();
                for (i, entry) in self.notifications.entries.iter().enumerate().rev() {
                    if self.notifications.matches_filter(entry) {
                        indices.push(i);
                        signatures.push(notification_signature(entry));
                    }
                }
                sync_tauri_variable_list_state_by_signatures(
                    state,
                    cache,
                    "notifications-sidebar",
                    &signatures,
                    notification_spec,
                );
                Arc::new(indices)
            })
            .clone();
        let row_count = notification_rows.len();
        let notification_list_state = state.clone();
        let frame = self.clone();

        div()
            .flex_1()
            .min_h(px(0.0))
            .w_full()
            .flex()
            .flex_col()
            .child(self.render_notifications_toolbar(severity_trigger, kind_trigger))
            .child(
                div()
                    .id("notifications-sidebar-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .when(row_count == 0, |content| {
                        content.child(self.render_activity_empty_state(
                            LucideIcon::Inbox,
                            self.i18n.t("event_log.notification_empty"),
                        ))
                    })
                    .when(row_count > 0, |content| {
                        content.child(tauri_virtual_list(
                            notification_list_state,
                            notification_spec,
                            move |index, _window, _cx| {
                                frame.render_notification_row(
                                    &frame.notifications.entries[notification_rows[index]],
                                )
                            },
                        ))
                    }),
            )
            .into_any_element()
    }

    fn render_notifications_toolbar(
        &self,
        severity_trigger: AnyElement,
        kind_trigger: AnyElement,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let status = self.notifications.filter.status;
        let unread_count = if self.notifications.dnd_enabled {
            0
        } else {
            self.notifications.unread_count
        };
        let dnd_tooltip = self.i18n.t(if self.notifications.dnd_enabled {
            "event_log.dnd.disable"
        } else {
            "event_log.dnd.enable"
        });

        let mark_all_read_label = self.i18n.t("event_log.mark_all_read");
        let clear_label = self.i18n.t("event_log.clear");

        let status_item =
            |label: String, badge: Option<u32>, active: bool, this: &Self| -> AnyElement {
                let active_bg = if modern {
                    if theme.is_light() {
                        rgb(theme.bg_card)
                    } else {
                        rgb(theme.bg_elevated)
                    }
                } else {
                    rgba((theme.accent << 8) | ACTIVITY_TOOLBAR_ACTIVE_BACKGROUND_ALPHA)
                };
                let active_border = if modern {
                    oxideterm_gpui_ui::control_border_color(&this.tokens)
                } else {
                    rgba((theme.accent << 8) | ACTIVITY_TOOLBAR_ACTIVE_BORDER_ALPHA)
                };
                let hover_bg = if active {
                    active_bg
                } else if modern {
                    oxideterm_gpui_ui::control_soft_hover_color(&this.tokens)
                } else {
                    rgb(theme.bg_hover)
                };
                let radius = if modern {
                    this.tokens.radii.modern_capsule(24.0)
                } else {
                    this.tokens.radii.sm
                };
                div()
                    .h(px(24.0))
                    .px(px(10.0))
                    .rounded(px(radius))
                    .border_1()
                    .border_color(if active {
                        active_border
                    } else {
                        rgba(0x00000000)
                    })
                    .when(active, |el| el.bg(active_bg))
                    .flex()
                    .items_center()
                    .gap(px(5.0))
                    .text_size(px(this.tokens.metrics.ui_text_xs))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(if active {
                        theme.accent
                    } else {
                        theme.text_muted
                    }))
                    .cursor_pointer()
                    .hover(move |el| el.bg(hover_bg))
                    .child(label)
                    .when_some(badge.filter(|&count| count > 0), |el, count| {
                        el.child(
                            div()
                                .px(px(5.0))
                                .rounded_full()
                                .bg(rgba((theme.accent << 8) | 0x20))
                                .text_size(px(this.tokens.metrics.ui_text_2xs))
                                .text_color(rgb(theme.accent))
                                .child(if count > 99 {
                                    "99+".to_string()
                                } else {
                                    count.to_string()
                                }),
                        )
                    })
                    .when(!active, |el| {
                        el.on_mouse_down(
                            MouseButton::Left,
                            this.listener(NotificationRequest::CycleStatus),
                        )
                    })
                    .into_any_element()
            };

        let status_switcher = self
            .activity_toolbar_group()
            .child(status_item(
                self.i18n.t("event_log.all"),
                None,
                status == NotificationStatusFilter::All,
                self,
            ))
            .child(status_item(
                self.i18n.t("event_log.notification_status.unread"),
                Some(unread_count),
                status == NotificationStatusFilter::Unread,
                self,
            ));

        self.activity_toolbar_shell()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(self.tokens.spacing.two))
            .child(status_switcher)
            .child(severity_trigger)
            .child(kind_trigger)
            .child(div().flex_1())
            .child(self.render_activity_chip_button(
                "notification-toolbar-dnd",
                Some(LucideIcon::Bell),
                self.i18n.t("event_log.dnd.on"),
                dnd_tooltip,
                self.notifications.dnd_enabled,
                true,
                NotificationRequest::ToggleDnd,
            ))
            .child(self.render_activity_chip_button(
                "notification-toolbar-mark-all-read",
                Some(LucideIcon::Check),
                mark_all_read_label.clone(),
                mark_all_read_label,
                false,
                false,
                NotificationRequest::MarkAllRead,
            ))
            .child(self.render_activity_icon_button(
                "notification-toolbar-clear",
                LucideIcon::Trash2,
                clear_label,
                false,
                NotificationRequest::Clear,
            ))
            .into_any_element()
    }

    fn render_activity_chip_button(
        &self,
        id: &'static str,
        icon: Option<LucideIcon>,
        label: String,
        tooltip: String,
        active: bool,
        warning_tone: bool,
        request: NotificationRequest,
    ) -> AnyElement {
        let tokens = self.tokens;
        let theme = tokens.ui;
        let modern = tokens.is_modern_shell();
        let active_color = if warning_tone {
            theme.warning
        } else {
            theme.accent
        };
        let bg = if active {
            rgba((active_color << 8) | ACTIVITY_TOOLBAR_ACTIVE_BACKGROUND_ALPHA)
        } else if modern {
            oxideterm_gpui_ui::control_soft_fill_color(&tokens)
        } else {
            rgba(0x00000000)
        };
        let border = if active {
            rgba((active_color << 8) | ACTIVITY_TOOLBAR_ACTIVE_BORDER_ALPHA)
        } else if modern {
            oxideterm_gpui_ui::control_border_color(&tokens)
        } else {
            rgb(theme.border)
        };
        let text_color = if active {
            rgb(active_color)
        } else {
            rgb(theme.text)
        };
        let hover_bg = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&tokens)
        } else {
            rgb(theme.bg_hover)
        };
        let radius = if modern {
            tokens.radii.modern_capsule(ACTIVITY_TOOLBAR_BUTTON_SIZE)
        } else {
            tokens.radii.sm
        };
        div()
            .id(id)
            .aria_label(tooltip.clone())
            .flex_none()
            .h(px(ACTIVITY_TOOLBAR_BUTTON_SIZE))
            .px(px(10.0))
            .rounded(px(radius))
            .border_1()
            .border_color(border)
            .bg(bg)
            .flex()
            .items_center()
            .gap(px(5.0))
            .whitespace_nowrap()
            .text_size(px(tokens.metrics.ui_text_xs))
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(text_color)
            .cursor_pointer()
            .hover(move |button| button.bg(hover_bg))
            .when_some(icon, |button, icon| {
                button.child(Self::render_lucide_icon(icon, 13.0, text_color))
            })
            .child(label)
            .tooltip(move |_, cx| {
                oxideterm_gpui_ui::tooltip::tooltip_view(tokens, tooltip.clone(), None, cx)
            })
            .on_mouse_down(MouseButton::Left, self.listener(request))
            .into_any_element()
    }

    fn render_activity_icon_button(
        &self,
        id: &'static str,
        icon: LucideIcon,
        tooltip: String,
        active: bool,
        request: NotificationRequest,
    ) -> AnyElement {
        let tokens = self.tokens;
        let theme = tokens.ui;
        let modern = tokens.is_modern_shell();
        let icon_color = if active {
            rgb(theme.accent)
        } else {
            rgb(theme.text_muted)
        };
        oxideterm_gpui_ui::button::icon_button(
            &tokens,
            Self::render_lucide_icon(icon, ACTIVITY_TOOLBAR_ICON_SIZE, icon_color),
            oxideterm_gpui_ui::button::IconButtonOptions {
                background: active
                    .then(|| rgba((theme.accent << 8) | ACTIVITY_TOOLBAR_ACTIVE_BACKGROUND_ALPHA)),
                border: active
                    .then(|| rgba((theme.accent << 8) | ACTIVITY_TOOLBAR_ACTIVE_BORDER_ALPHA)),
                hover_background: Some(if modern {
                    oxideterm_gpui_ui::control_soft_hover_color(&tokens)
                } else {
                    rgb(theme.bg_hover)
                }),
                ..oxideterm_gpui_ui::button::IconButtonOptions::opaque_toolbar(
                    ACTIVITY_TOOLBAR_BUTTON_SIZE,
                    oxideterm_gpui_ui::button::ButtonRadius::Sm,
                )
            },
        )
        .when(modern, |button| {
            button.rounded(px(tokens.radii.modern_scaled(6.0, 10.0)))
        })
        .id(id)
        .aria_label(tooltip.clone())
        .tooltip(move |_, cx| {
            oxideterm_gpui_ui::tooltip::tooltip_view(tokens, tooltip.clone(), None, cx)
        })
        .on_mouse_down(MouseButton::Left, self.listener(request))
        .into_any_element()
    }

    fn activity_toolbar_shell(&self) -> gpui::Div {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        // The full-page toolbar uses compact grouped controls so icon actions
        // remain subordinate to the notification content and page switcher.
        div()
            .min_h(px(ACTIVITY_TOOLBAR_BUTTON_SIZE + self.tokens.spacing.three))
            .gap(px(self.tokens.spacing.two))
            .px(px(self.tokens.spacing.three))
            .py(px(6.0))
            .border_b_1()
            .border_color(if modern {
                oxideterm_gpui_ui::hairline_divider_color(&self.tokens, self.has_background)
            } else {
                rgb(theme.border)
            })
    }

    fn activity_toolbar_group(&self) -> gpui::Div {
        oxideterm_gpui_ui::semantic_surface(
            &self.tokens,
            oxideterm_gpui_ui::SurfaceOptions::new(oxideterm_gpui_ui::SurfaceKind::InsetGroup)
                .padding(oxideterm_gpui_ui::SurfacePadding::None)
                .has_background_image(self.has_background),
        )
        .flex()
        .items_center()
        .gap(px(ACTIVITY_TOOLBAR_GROUP_PADDING))
        .p(px(ACTIVITY_TOOLBAR_GROUP_PADDING))
    }

    fn render_activity_empty_state(&self, icon: LucideIcon, label: String) -> AnyElement {
        let theme = self.tokens.ui;
        oxideterm_gpui_ui::empty_state(
            &self.tokens,
            Self::render_lucide_icon(icon, ACTIVITY_EMPTY_STATE_ICON_SIZE, rgb(theme.accent)),
            label,
            None,
            None,
        )
        .into_any_element()
    }

    fn render_notification_row(&self, entry: &NotificationEntry) -> AnyElement {
        let theme = self.tokens.ui;
        let id = entry.id;
        let (icon, accent) = match entry.severity {
            NotificationSeverity::Info => (LucideIcon::Info, theme.accent),
            NotificationSeverity::Warning => (LucideIcon::AlertTriangle, theme.warning),
            NotificationSeverity::Error => (LucideIcon::AlertCircle, theme.error),
            NotificationSeverity::Critical => (LucideIcon::Shield, theme.error),
        };
        let kind = self.i18n.t_ref(notification_kind_key(entry.kind));
        let status_unread = entry.status == NotificationStatus::Unread;
        let mut metadata = format_notification_relative_time(&self.i18n, entry.created_at);
        let (scope, scope_id) = match &entry.scope {
            NotificationScope::Global => {
                (self.i18n.t_ref("event_log.notification_scope.global"), None)
            }
            NotificationScope::Node(id) => {
                (self.i18n.t_ref("event_log.category.node"), Some(id.trim()))
            }
            NotificationScope::Connection(id) => (
                self.i18n.t_ref("event_log.category.connection"),
                Some(id.trim()),
            ),
        };
        const SEPARATOR: &str = " · ";
        metadata.reserve(
            kind.len()
                + scope.len()
                + 2 * SEPARATOR.len()
                + scope_id.map_or(0, |id| id.len().min(16) + 2),
        );
        metadata.push_str(SEPARATOR);
        metadata.push_str(kind);
        metadata.push_str(SEPARATOR);
        metadata.push_str(scope);
        if let Some(id) = scope_id {
            metadata.push_str(": ");
            if id.len() <= 16 {
                metadata.push_str(id);
            } else {
                metadata.push_str(&id[..id.floor_char_boundary(12)]);
                metadata.push('…');
            }
        }

        let action = self.actions.label(entry);
        let modern = self.tokens.is_modern_shell();
        let seam = if modern {
            oxideterm_gpui_ui::hairline_divider_color(&self.tokens, self.has_background)
        } else {
            rgb(theme.border)
        };
        let row_hover = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
        } else {
            rgb(theme.bg_hover)
        };
        let unread_bg = if modern {
            rgba((theme.accent << 8) | 0x0C)
        } else {
            rgba((theme.accent << 8) | 0x0A)
        };
        let dismiss_radius = if modern {
            self.tokens.radii.modern_capsule(22.0)
        } else {
            self.tokens.radii.sm
        };
        let action_radius = if modern {
            self.tokens
                .radii
                .modern_capsule(self.tokens.metrics.ui_button_sm_height)
        } else {
            self.tokens.radii.md
        };

        div()
            .w_full()
            .px(px(14.0))
            .py(px(10.0))
            .border_b_1()
            .border_color(seam)
            .when(status_unread, |row| row.bg(unread_bg))
            .hover(move |row| row.bg(row_hover))
            .cursor_pointer()
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(10.0))
                    .child(div().mt(px(2.0)).child(Self::render_lucide_icon(
                        icon,
                        15.0,
                        rgb(accent),
                    )))
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(
                                        div()
                                            .min_w(px(0.0))
                                            .flex_1()
                                            .truncate()
                                            .text_size(px(self.tokens.metrics.ui_text_sm))
                                            .font_weight(if status_unread {
                                                gpui::FontWeight::SEMIBOLD
                                            } else {
                                                gpui::FontWeight::MEDIUM
                                            })
                                            .text_color(rgb(theme.text_heading))
                                            .child(oxideterm_gpui_ui::mask_if_privacy_text(
                                                &entry.title,
                                            )),
                                    )
                                    .when(
                                        status_unread && !self.notifications.dnd_enabled,
                                        |row| {
                                            row.child(
                                                div()
                                                    .flex_shrink_0()
                                                    .size(px(7.0))
                                                    .rounded_full()
                                                    .bg(rgb(theme.accent)),
                                            )
                                        },
                                    ),
                            )
                            .when_some(entry.body.as_deref(), |body, detail| {
                                body.child(
                                    div()
                                        .mt_1()
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .line_height(px(17.0))
                                        .text_color(rgb(theme.text_muted))
                                        .child(oxideterm_gpui_ui::mask_if_privacy_text(detail)),
                                )
                            })
                            .child(
                                div()
                                    .mt_1()
                                    .truncate()
                                    .text_size(px(self.tokens.metrics.ui_text_2xs))
                                    .text_color(rgb(theme.text_muted))
                                    .child(metadata),
                            ),
                    )
                    .when_some(action, |row, label| {
                        row.child(
                            oxideterm_gpui_ui::button::toolbar_action_button(
                                &self.tokens,
                                self.i18n.t(label),
                                None,
                                oxideterm_gpui_ui::button::ToolbarButtonOptions::default(),
                                self.listener(NotificationRequest::InvokeAction(id)),
                            )
                            .rounded(px(action_radius)),
                        )
                    })
                    .child(
                        div()
                            .size(px(22.0))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(dismiss_radius))
                            .cursor_pointer()
                            .hover(move |button| button.bg(row_hover))
                            .child(Self::render_lucide_icon(
                                LucideIcon::X,
                                12.0,
                                rgb(theme.text_muted),
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                self.listener(NotificationRequest::Dismiss(id)),
                            ),
                    ),
            )
            .on_mouse_down(
                MouseButton::Left,
                self.listener(NotificationRequest::MarkRead(id)),
            )
            .into_any_element()
    }
}
fn notification_kind_key(kind: NotificationKind) -> &'static str {
    match kind {
        NotificationKind::Connection => "event_log.category.connection",
        NotificationKind::Security => "event_log.category.security",
        NotificationKind::Transfer => "event_log.category.file",
        NotificationKind::Update => "event_log.notification_kind.update",
        NotificationKind::Health => "event_log.notification_kind.health",
        NotificationKind::Plugin => "event_log.notification_kind.plugin",
        NotificationKind::Agent => "event_log.notification_kind.agent",
    }
}

fn format_notification_relative_time(i18n: &I18n, created_at: web_time::SystemTime) -> String {
    let elapsed_secs = web_time::SystemTime::now()
        .duration_since(created_at)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    if elapsed_secs < 60 {
        i18n.t("sessionManager.time.just_now")
    } else if elapsed_secs < 3600 {
        i18n.t_ref("sessionManager.time.minutes_ago")
            .replace("{{count}}", &(elapsed_secs / 60).to_string())
    } else if elapsed_secs < 86_400 {
        i18n.t_ref("sessionManager.time.hours_ago")
            .replace("{{count}}", &(elapsed_secs / 3600).to_string())
    } else {
        i18n.t_ref("sessionManager.time.days_ago")
            .replace("{{count}}", &(elapsed_secs / 86_400).to_string())
    }
}

fn notification_signature(entry: &NotificationEntry) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    // The variable-height list must be invalidated when visible text or
    // read state changes, mirroring React keys plus prop updates in
    // Tauri's NotificationsPanel.
    std::hash::Hash::hash(&entry.id, &mut hasher);
    std::hash::Hash::hash(&(entry.status as u8), &mut hasher);
    std::hash::Hash::hash(&(entry.kind as u8), &mut hasher);
    std::hash::Hash::hash(&(entry.severity as u8), &mut hasher);
    std::hash::Hash::hash(&entry.title, &mut hasher);
    std::hash::Hash::hash(&entry.body, &mut hasher);
    match &entry.scope {
        NotificationScope::Global => {
            std::hash::Hash::hash(&0u8, &mut hasher);
        }
        NotificationScope::Node(node_id) => {
            std::hash::Hash::hash(&1u8, &mut hasher);
            std::hash::Hash::hash(node_id, &mut hasher);
        }
        NotificationScope::Connection(connection_id) => {
            std::hash::Hash::hash(&2u8, &mut hasher);
            std::hash::Hash::hash(connection_id, &mut hasher);
        }
    }
    std::hash::Hasher::finish(&hasher)
}

pub fn notification_center_view_index(view: ActivityView) -> usize {
    match view {
        ActivityView::Notifications => 0,
        ActivityView::EventLog => 1,
    }
}
