//! Shared Cloud Sync layout. Only the desktop session supplies live sync operations.
pub mod guide;
pub mod widgets;
use gpui::{prelude::*, *};
use guide::{CLOUD_SYNC_GUIDE_STEP_KEYS, CloudSyncGuideSpec};
use oxideterm_gpui_ui::{
    SurfaceKind, SurfaceOptions, SurfacePadding, semantic_surface,
    virtual_list::{TauriVirtualListSpec, tauri_virtual_list},
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;
use std::{
    hash::{Hash, Hasher},
    rc::Rc,
};
use widgets::*;

pub const CLOUD_SYNC_SWITCHER_ID: &str = "cloud-sync-tab-bar";
const CLOUD_SYNC_TAB_BAR_WIDTH: f32 = 396.0; // Three equal header tabs leave room for translated labels.
const CLOUD_SYNC_BODY_LINE_HEIGHT: f32 = 20.0; // Compact body copy must not override page-header text metrics.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum CloudSyncTab {
    Overview,
    Configure,
    History,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum CloudSyncSection {
    Header,
    Guide,
    Status,
    Actions,
    Preview,
    Rollback,
    History,
    RecentHistory,
    ConfigConnection,
    ConfigScope,
    ConfigCoverage,
    ConfigPreflight,
    ConfigHealth,
    ConfigNotes,
}
#[derive(Clone, Copy)]
pub enum SelectableTextRole {
    PlainDocument,
    NonSelectable,
}
pub type CloudSyncTextRenderer =
    Rc<dyn Fn(SelectableTextRole, u64, String, u32, &mut App) -> AnyElement>;
pub fn selectable_text_id(scope: &str, key: impl Hash) -> u64 {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    scope.hash(&mut hasher);
    key.hash(&mut hasher);
    hasher.finish()
}
pub fn cloud_sync_tab_index(tab: CloudSyncTab) -> usize {
    match tab {
        CloudSyncTab::Overview => 0,
        CloudSyncTab::Configure => 1,
        CloudSyncTab::History => 2,
    }
}
fn cloud_sync_root_bg(color: u32, has_background: bool) -> Rgba {
    if has_background {
        cloud_sync_theme_alpha(0x000000, 0x00)
    } else {
        rgb(color)
    }
}

fn cloud_sync_theme_alpha(color: u32, alpha: u32) -> Rgba {
    rgba((color << 8) | alpha)
}
pub fn sections(
    active_tab: CloudSyncTab,
    has_pending_preview: bool,
    rollback: bool,
    dirty: bool,
    health: bool,
) -> Vec<CloudSyncSection> {
    let mut sections = vec![CloudSyncSection::Header];
    if has_pending_preview {
        sections.push(CloudSyncSection::Preview);
    }
    match active_tab {
        CloudSyncTab::Overview => {
            sections.push(CloudSyncSection::Status);
            sections.push(CloudSyncSection::RecentHistory);
            if rollback {
                sections.push(CloudSyncSection::Rollback);
            }
        }
        CloudSyncTab::Configure => {
            sections.push(CloudSyncSection::ConfigConnection);
            sections.push(CloudSyncSection::Guide);
            sections.push(CloudSyncSection::ConfigScope);
            if dirty {
                sections.push(CloudSyncSection::ConfigPreflight);
            }
            if health {
                sections.push(CloudSyncSection::ConfigHealth);
            }
        }
        CloudSyncTab::History => {
            sections.push(CloudSyncSection::History);
            if rollback {
                sections.push(CloudSyncSection::Rollback);
            }
        }
    }
    sections
}

#[derive(Clone, Copy, Eq, PartialEq, Hash)]
pub enum ScopeField {
    Connections,
    Forwards,
    QuickCommands,
    SerialProfiles,
    ContainerProfiles,
    BleProfiles,
    TelnetProfiles,
    MoshProfiles,
    EtProfiles,
    RemoteDesktopProfiles,
    SensitiveCredentials,
    AppSettings,
    PluginSettings,
}
pub const SCOPE_FIELDS: &[(ScopeField, &str)] = &[
    (
        ScopeField::Connections,
        "plugin.cloud_sync.settings.sync_connections",
    ),
    (
        ScopeField::Forwards,
        "plugin.cloud_sync.settings.sync_forwards",
    ),
    (
        ScopeField::QuickCommands,
        "plugin.cloud_sync.settings.sync_quick_commands",
    ),
    (
        ScopeField::SerialProfiles,
        "plugin.cloud_sync.settings.sync_serial_profiles",
    ),
    (
        ScopeField::ContainerProfiles,
        "plugin.cloud_sync.settings.sync_container_profiles",
    ),
    (
        ScopeField::BleProfiles,
        "plugin.cloud_sync.settings.sync_ble_profiles",
    ),
    (
        ScopeField::TelnetProfiles,
        "plugin.cloud_sync.settings.sync_telnet_profiles",
    ),
    (
        ScopeField::MoshProfiles,
        "plugin.cloud_sync.settings.sync_mosh_profiles",
    ),
    (
        ScopeField::EtProfiles,
        "plugin.cloud_sync.settings.sync_et_profiles",
    ),
    (
        ScopeField::RemoteDesktopProfiles,
        "plugin.cloud_sync.settings.sync_remote_desktop_profiles",
    ),
    (
        ScopeField::SensitiveCredentials,
        "plugin.cloud_sync.settings.sync_sensitive_credentials",
    ),
    (
        ScopeField::AppSettings,
        "plugin.cloud_sync.settings.sync_app_settings",
    ),
    (
        ScopeField::PluginSettings,
        "plugin.cloud_sync.settings.sync_plugin_settings",
    ),
];

pub fn anchored_config_field(
    tokens: &ThemeTokens,
    label: AnyElement,
    id: oxideterm_gpui_ui::select::SelectAnchorId,
    trigger: impl IntoElement,
    on_bounds: impl FnOnce(oxideterm_gpui_ui::select::OverlayAnchor, &mut Window, &mut App) + 'static,
) -> AnyElement {
    cloud_sync_select_field(
        tokens,
        label,
        div()
            .relative()
            .w_full()
            .child(oxideterm_gpui_ui::select::select_anchor_probe(
                id, trigger, on_bounds,
            ))
            .into_any_element(),
        None,
    )
}
pub struct CloudPage<'a> {
    pub tokens: ThemeTokens,
    pub i18n: &'a I18n,
    pub has_background: bool,
    pub mono_font_family: SharedString,
    pub selectable_text: &'a CloudSyncTextRenderer,
}

pub fn render_panel(
    tokens: &ThemeTokens,
    has_background: bool,
    state: ListState,
    spec: TauriVirtualListSpec,
    overlay: Option<AnyElement>,
    scroll: impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static,
    row: impl Fn(usize, &mut App) -> Option<(CloudSyncSection, usize, AnyElement)> + 'static,
) -> AnyElement {
    let theme = tokens.ui;
    let padding = tokens.metrics.settings_content_padding;
    let gap = tokens.metrics.settings_page_gap;
    let content_max_width = tokens.metrics.settings_content_max_width;
    div()
        .relative()
        .size_full()
        .child(
            div()
                .id("cloud-sync-scroll")
                .size_full()
                .on_scroll(scroll)
                .bg(cloud_sync_root_bg(theme.bg, has_background))
                .text_color(rgb(theme.text))
                .text_size(px(tokens.metrics.ui_text_sm))
                .child(tauri_virtual_list(state, spec, move |index, _, cx| {
                    let Some((section, section_count, body)) = row(index, cx) else {
                        return div().into_any_element();
                    };
                    let mut content = div().w_full().min_w(px(0.0)).px(px(padding)).pb(px(gap));
                    if index == 0 {
                        content = content.pt(px(padding));
                    }
                    if index + 1 == section_count {
                        content = content.pb(px(padding));
                    }
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .flex()
                        .when(section != CloudSyncSection::Header, |item| {
                            item.line_height(px(CLOUD_SYNC_BODY_LINE_HEIGHT))
                        })
                        .child(
                            content.child(
                                // Match the shared settings reading measure on wide viewports.
                                div()
                                    .w_full()
                                    .min_w(px(0.0))
                                    .max_w(px(content_max_width))
                                    .mx_auto()
                                    .child(body),
                            ),
                        )
                        .into_any_element()
                })),
        )
        .children(overlay)
        .into_any_element()
}

impl CloudPage<'_> {
    fn render_display_text_with_role(
        &self,
        role: SelectableTextRole,
        scope: &str,
        key: impl std::hash::Hash,
        text: impl Into<String>,
        color: u32,
        cx: &mut App,
    ) -> AnyElement {
        let text = text.into();
        let id = selectable_text_id(scope, (key, text.as_str()));
        (self.selectable_text)(role, id, text, color, cx)
    }
    fn render_selectable_text_scoped(
        &self,
        scope: &str,
        key: impl std::hash::Hash,
        text: impl Into<String>,
        color: u32,
        cx: &mut App,
    ) -> AnyElement {
        self.render_display_text_with_role(
            SelectableTextRole::PlainDocument,
            scope,
            key,
            text,
            color,
            cx,
        )
    }

    fn render_selectable_text(
        &self,
        id: u64,
        text: impl Into<String>,
        color: u32,
        cx: &mut App,
    ) -> AnyElement {
        self.render_display_text_with_role(
            SelectableTextRole::PlainDocument,
            "cloud-sync-text",
            id,
            text,
            color,
            cx,
        )
    }

    fn render_lucide_icon(icon: &'static str, size: f32, color: Rgba) -> AnyElement {
        svg()
            .path(icon)
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }

    pub fn header(
        &self,
        active: CloudSyncTab,
        previous: CloudSyncTab,
        transition: bool,
        description: &str,
        select: impl Fn(CloudSyncTab, &mut Window, &mut App) + Clone + 'static,
    ) -> AnyElement {
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap(px(self.tokens.metrics.settings_page_gap))
            .child(oxideterm_gpui_ui::page_header(
                &self.tokens,
                self.i18n.t("plugin.cloud_sync.panel_title"),
                Some(self.i18n.t(description)),
                Some(self.tab_bar(active, previous, transition, select)),
            ))
            .child(div().w_full().h(px(1.0)).bg(rgb(self.tokens.ui.border)))
            .into_any_element()
    }

    fn tab_bar(
        &self,
        active_tab: CloudSyncTab,
        previous_tab: CloudSyncTab,
        transition: bool,
        select: impl Fn(CloudSyncTab, &mut Window, &mut App) + Clone + 'static,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let render_tab = |tab: CloudSyncTab,
                          icon: &'static str,
                          label_key: &'static str,
                          active: bool,
                          this: &Self|
         -> AnyElement {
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
                .child(this.i18n.t(label_key));
            oxideterm_gpui_ui::segmented_control_item_content(
                &this.tokens,
                active,
                content.into_any_element(),
            )
            .on_mouse_down(MouseButton::Left, {
                let select = select.clone();
                move |_, w, cx| select(tab, w, cx)
            })
            .into_any_element()
        };

        let items = vec![
            render_tab(
                CloudSyncTab::Overview,
                "lucide/cloud.svg",
                "plugin.cloud_sync.tabs.overview",
                active_tab == CloudSyncTab::Overview,
                self,
            ),
            render_tab(
                CloudSyncTab::Configure,
                "lucide/settings.svg",
                "plugin.cloud_sync.tabs.configure",
                active_tab == CloudSyncTab::Configure,
                self,
            ),
            render_tab(
                CloudSyncTab::History,
                "lucide/clock.svg",
                "plugin.cloud_sync.tabs.history",
                active_tab == CloudSyncTab::History,
                self,
            ),
        ];
        let tab_bar_width = oxideterm_gpui_ui::estimate_segmented_control_width(
            &self.tokens,
            CLOUD_SYNC_TAB_BAR_WIDTH,
            540.0,
            true,
            [
                (self.i18n.t("plugin.cloud_sync.tabs.overview"), None),
                (self.i18n.t("plugin.cloud_sync.tabs.configure"), None),
                (self.i18n.t("plugin.cloud_sync.tabs.history"), None),
            ]
            .iter()
            .map(|(label, badge)| (label.as_str(), *badge)),
        );
        let active_index = cloud_sync_tab_index(active_tab);
        oxideterm_gpui_ui::segmented_control(
            &self.tokens,
            CLOUD_SYNC_SWITCHER_ID,
            oxideterm_gpui_ui::SegmentedControlOptions::new(
                active_index,
                cloud_sync_tab_index(previous_tab),
                3,
            )
            .user_transition_active(transition)
            .has_background_image(self.has_background)
            .compact(tab_bar_width),
            items,
        )
        .into_any_element()
        .into_any_element()
    }

    pub fn overview(
        &self,
        backend_label: String,
        namespace: Option<String>,
        dirty: Option<String>,
        last_sync: Option<String>,
        toolbar: Option<AnyElement>,
        cx: &mut App,
    ) -> Div {
        let theme = self.tokens.ui;
        let headline = match namespace
            .as_deref()
            .filter(|value| !value.trim().is_empty())
        {
            Some(ns) => format!("{backend_label} · {ns}"),
            None => backend_label.clone(),
        };
        let top_row = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .child(
                div()
                    .min_w(px(0.0))
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex_shrink_0()
                            .size(px(36.0))
                            .rounded(px(cloud_sync_nested_radius(&self.tokens)))
                            .bg(rgba((theme.accent << 8) | CLOUD_SYNC_ACCENT_TINT_ALPHA))
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(Self::render_lucide_icon(
                                "lucide/cloud.svg",
                                18.0,
                                rgb(theme.accent),
                            )),
                    )
                    .child(
                        div()
                            .min_w(px(0.0))
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .text_size(px(self.tokens.metrics.ui_text_sm))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(rgb(theme.text_heading))
                                    .child(self.render_selectable_text(
                                        selectable_text_id(
                                            "cloud-sync-overview-headline",
                                            &headline,
                                        ),
                                        headline,
                                        theme.text_heading,
                                        cx,
                                    )),
                            )
                            .when_some(last_sync.as_ref(), |col, time| {
                                let label = self.i18n.t("plugin.cloud_sync.fields.last_sync");
                                let line = format!("{label}: {time}");
                                col.child(
                                    div()
                                        .text_size(px(self.tokens.metrics.ui_text_xs))
                                        .text_color(rgb(theme.text_muted))
                                        .child(self.render_selectable_text(
                                            selectable_text_id(
                                                "cloud-sync-overview-subtitle",
                                                &line,
                                            ),
                                            line,
                                            theme.text_muted,
                                            cx,
                                        )),
                                )
                            }),
                    ),
            )
            .children(toolbar);

        let facts = div()
            .w_full()
            .min_w(px(0.0))
            .pt(px(12.0))
            .border_t_1()
            .border_color(cloud_sync_hairline_color(&self.tokens))
            .flex()
            .flex_wrap()
            .gap_x(px(20.0))
            .gap_y(px(12.0))
            .child(self.render_cloud_sync_overview_fact(
                "lucide/server.svg",
                "plugin.cloud_sync.fields.backend",
                backend_label,
                false,
                cx,
            ))
            .when_some(namespace, |facts, namespace| {
                facts.child(self.render_cloud_sync_overview_fact(
                    "lucide/hash.svg",
                    "plugin.cloud_sync.fields.namespace",
                    namespace,
                    true,
                    cx,
                ))
            })
            .when_some(dirty, |facts, value| {
                facts.child(self.render_cloud_sync_overview_fact(
                    "lucide/activity.svg",
                    "plugin.cloud_sync.fields.local_dirty",
                    value,
                    false,
                    cx,
                ))
            })
            .when_some(last_sync, |facts, value| {
                facts.child(self.render_cloud_sync_overview_fact(
                    "lucide/clock.svg",
                    "plugin.cloud_sync.fields.last_sync",
                    value,
                    true,
                    cx,
                ))
            });

        self.card(self.has_background).child(top_row).child(facts)
    }
    fn render_cloud_sync_overview_fact(
        &self,
        icon: &'static str,
        label_key: &'static str,
        value: String,
        use_mono: bool,
        cx: &mut App,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let label = self.i18n.t(label_key);
        div()
            .min_w(px(150.0))
            .flex_1()
            .flex()
            .items_start()
            .gap(px(8.0))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .text_color(rgb(theme.text_muted))
            .child(div().pt(px(2.0)).child(Self::render_lucide_icon(
                icon,
                14.0,
                rgb(theme.text_muted),
            )))
            .child(
                div()
                    .min_w(px(0.0))
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .child(div().text_color(rgb(theme.text_muted)).child(
                        self.render_display_text_with_role(
                            SelectableTextRole::NonSelectable,
                            "cloud-sync-overview-fact-label",
                            label_key,
                            label,
                            theme.text_muted,
                            cx,
                        ),
                    ))
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_sm))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.text_heading))
                            .when(use_mono, |el| el.font_family(self.mono_font_family.clone()))
                            .child(self.render_selectable_text(
                                selectable_text_id(
                                    "cloud-sync-overview-fact-value",
                                    (label_key, &value),
                                ),
                                value,
                                theme.text_heading,
                                cx,
                            )),
                    ),
            )
            .into_any_element()
    }

    pub fn guide(
        &self,
        guide: CloudSyncGuideSpec,
        backend_key: String,
        expanded: bool,
        show_steps: bool,
        toggle: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        cx: &mut App,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let header = div()
            .w_full()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(8.0))
            .cursor(CursorStyle::PointingHand)
            .on_mouse_down(MouseButton::Left, toggle)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.0))
                    .child(oxideterm_gpui_ui::motion::animated_chevron(
                        &self.tokens,
                        "cloud-sync-guide-chevron",
                        svg()
                            .path("lucide/chevron-right.svg")
                            .size(px(14.0))
                            .text_color(rgb(theme.text_muted)),
                        expanded,
                    ))
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(rgb(theme.text_heading))
                            .child(self.i18n.t("plugin.cloud_sync.sections.quick_start")),
                    )
                    .child(
                        div()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t(guide.title_key)),
                    ),
            );
        if !expanded {
            return self
                .card(self.has_background)
                .py(px(12.0))
                .gap(px(0.0))
                .child(header)
                .into_any_element();
        }
        let examples = guide
            .examples
            .into_iter()
            .map(|example| {
                let label = self.i18n.t(example.label_key);
                let value = self.i18n.t(example.value_key);
                CloudSyncGuideExampleElements {
                    label: self.render_display_text_with_role(
                        SelectableTextRole::NonSelectable,
                        "cloud-sync-guide-example-label",
                        (&label, &value),
                        format!("{label}:"),
                        theme.text_muted,
                        cx,
                    ),
                    value: self.render_selectable_text_scoped(
                        "cloud-sync-guide-example-value",
                        (&label, &value),
                        value.clone(),
                        theme.accent,
                        cx,
                    ),
                }
            })
            .collect::<Vec<_>>();
        let guide_body = cloud_sync_guide_body(
            &self.tokens,
            self.render_selectable_text_scoped(
                "cloud-sync-guide-description",
                &backend_key,
                self.i18n.t(guide.description_key),
                theme.text_muted,
                cx,
            ),
            if show_steps {
                self.render_cloud_sync_guide_steps(cx)
            } else {
                div().into_any_element()
            },
            Some(self.render_display_text_with_role(
                SelectableTextRole::NonSelectable,
                "cloud-sync-guide",
                "example-title",
                self.i18n.t("plugin.cloud_sync.guide.example_title"),
                theme.text_heading,
                cx,
            )),
            examples,
            guide.warning_key.map(|warning_key| {
                self.render_selectable_text_scoped(
                    "cloud-sync-guide-warning",
                    &backend_key,
                    self.i18n.t(warning_key),
                    theme.accent,
                    cx,
                )
            }),
            self.mono_font_family.clone(),
        );
        self.card(self.has_background)
            .gap(px(12.0))
            .child(header)
            .child(
                div()
                    .w_full()
                    .h(px(1.0))
                    .bg(cloud_sync_hairline_color(&self.tokens)),
            )
            .child(guide_body)
            .into_any_element()
    }

    fn render_cloud_sync_guide_steps(&self, cx: &mut App) -> AnyElement {
        let theme = self.tokens.ui;
        let mut list = div()
            .flex()
            .flex_col()
            .gap(px(4.0))
            .pl(px(20.0))
            .text_size(px(self.tokens.metrics.ui_text_sm))
            .line_height(px(20.0))
            .text_color(rgb(theme.text_muted));
        for (index, key) in CLOUD_SYNC_GUIDE_STEP_KEYS.iter().copied().enumerate() {
            list = list.child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(8.0))
                    .child(self.render_display_text_with_role(
                        SelectableTextRole::NonSelectable,
                        "cloud-sync-guide-step-index",
                        key,
                        format!("{}.", index + 1),
                        theme.text_muted,
                        cx,
                    ))
                    .child(self.render_selectable_text_scoped(
                        "cloud-sync-guide-step",
                        key,
                        self.i18n.t(key),
                        theme.text_muted,
                        cx,
                    )),
            );
        }
        list.into_any_element()
    }

    pub fn section_title(&self, key: &str, cx: &mut App) -> AnyElement {
        cloud_sync_section_title(
            &self.tokens,
            self.render_display_text_with_role(
                SelectableTextRole::NonSelectable,
                "cloud-sync-section-title",
                key,
                self.i18n.t(key),
                self.tokens.ui.text_heading,
                cx,
            ),
        )
    }

    pub fn card(&self, has_background: bool) -> Div {
        semantic_surface(
            &self.tokens,
            SurfaceOptions::new(SurfaceKind::Inspector)
                .padding(SurfacePadding::Spacious)
                .has_background_image(has_background),
        )
        .w_full()
        .min_w(px(0.0))
        .flex()
        .flex_col()
        .gap(px(16.0))
    }

    pub fn status_card(&self, card: Div, status: Option<AnyElement>, cx: &mut App) -> AnyElement {
        cloud_sync_titled_card(
            &self.tokens,
            self.section_title("plugin.cloud_sync.tabs.overview", cx),
            None,
            status,
            card,
        )
    }
    pub fn history_card(
        &self,
        recent: bool,
        content: Option<AnyElement>,
        action: Option<AnyElement>,
        cx: &mut App,
    ) -> AnyElement {
        let (title, scope) = if recent {
            (
                "plugin.cloud_sync.overview.recent_history",
                "cloud-sync-recent-history",
            )
        } else {
            (
                "plugin.cloud_sync.sections.sync_history",
                "cloud-sync-history",
            )
        };
        let body = content.unwrap_or_else(|| {
            cloud_sync_history_empty(
                &self.tokens,
                self.render_display_text_with_role(
                    SelectableTextRole::NonSelectable,
                    scope,
                    "empty",
                    self.i18n.t("plugin.cloud_sync.history_empty"),
                    self.tokens.ui.text_muted,
                    cx,
                ),
            )
        });
        cloud_sync_titled_card(
            &self.tokens,
            self.section_title(title, cx),
            None,
            action,
            self.card(self.has_background).child(body),
        )
    }
    pub fn configuration(
        &self,
        storage_rows: Vec<AnyElement>,
        encryption_rows: Vec<AnyElement>,
        behavior_rows: Vec<AnyElement>,
        oauth_button: Option<AnyElement>,
        trailing: Option<AnyElement>,
        footer: Option<AnyElement>,
        cx: &mut App,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let hairline = cloud_sync_hairline_color(&self.tokens);
        let sub_heading = |key: &str| {
            div()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme.text_muted))
                .child(self.i18n.t(key))
        };
        let mut card = self
            .card(self.has_background)
            .child(cloud_sync_form_grid(storage_rows))
            .when_some(oauth_button, |card, button| {
                card.child(div().flex().items_center().child(button))
            });
        if !encryption_rows.is_empty() {
            card = card
                .child(div().w_full().h(px(1.0)).bg(hairline))
                .child(sub_heading("plugin.cloud_sync.sections.encryption"))
                .child(cloud_sync_form_grid(encryption_rows));
        }
        if !behavior_rows.is_empty() {
            card = card
                .child(div().w_full().h(px(1.0)).bg(hairline))
                // The checkbox shares the control line with a labeled select.
                .child(cloud_sync_form_grid(behavior_rows).items_end());
        }
        if let Some(footer) = footer {
            card = card
                .child(div().w_full().h(px(1.0)).bg(hairline))
                .child(footer);
        }
        cloud_sync_titled_card(
            &self.tokens,
            self.section_title("plugin.cloud_sync.sections.connection_settings", cx),
            None,
            trailing,
            card,
        )
    }
    pub fn scope(
        &self,
        toggles: Vec<(ScopeField, AnyElement)>,
        app_settings_subgroup: Option<Div>,
        cx: &mut App,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let hairline = cloud_sync_hairline_color(&self.tokens);
        let mut connection_toggles = Vec::new();
        let mut sensitive_toggle = None;
        let mut app_settings_toggle = None;
        let mut plugin_settings_toggle = None;

        for (field, element) in toggles {
            match field {
                ScopeField::SensitiveCredentials => sensitive_toggle = Some(element),
                ScopeField::AppSettings => app_settings_toggle = Some(element),
                ScopeField::PluginSettings => plugin_settings_toggle = Some(element),
                _ => connection_toggles.push(element),
            }
        }

        let mut card = self
            .card(self.has_background)
            .gap(px(12.0))
            .child(cloud_sync_toggle_grid(&self.tokens, connection_toggles));

        if let Some(sensitive) = sensitive_toggle {
            card = card.child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .rounded(px(cloud_sync_nested_radius(&self.tokens)))
                    .border_1()
                    .border_color(rgba((theme.warning << 8) | CLOUD_SYNC_WARNING_BORDER_ALPHA))
                    .bg(rgba((theme.warning << 8) | CLOUD_SYNC_WARNING_TINT_ALPHA))
                    .px(px(12.0))
                    .py(px(6.0))
                    .flex()
                    .items_center()
                    .gap(px(10.0))
                    .child(Self::render_lucide_icon(
                        "lucide/shield.svg",
                        15.0,
                        rgb(theme.warning),
                    ))
                    .child(div().min_w(px(0.0)).flex_1().child(sensitive)),
            );
        }

        if app_settings_toggle.is_some() || plugin_settings_toggle.is_some() {
            let mut app_group = div().w_full().min_w(px(0.0)).flex().flex_col().gap(px(8.0));
            if let Some(app_toggle) = app_settings_toggle {
                app_group = app_group.child(div().px(px(8.0)).child(app_toggle));
            }
            if let Some(subgroup) = app_settings_subgroup {
                app_group = app_group.child(subgroup);
            }
            if let Some(plugin_toggle) = plugin_settings_toggle {
                app_group = app_group.child(div().px(px(8.0)).child(plugin_toggle));
            }
            card = card
                .child(div().w_full().h(px(1.0)).bg(hairline))
                .child(app_group);
        }

        cloud_sync_titled_card(
            &self.tokens,
            self.section_title("plugin.cloud_sync.sections.sync_scope", cx),
            None,
            None,
            card,
        )
    }
}
