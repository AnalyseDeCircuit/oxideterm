//! Plugin management views. Registry writes and native input routing stay with the host.
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    icons::LucideIcon,
    virtual_list::{TauriVirtualListSpec, tauri_virtual_list},
};
use oxideterm_i18n::I18n;
use oxideterm_plugin_manifest::NativePluginRegistryEntry as Entry;
use oxideterm_theme::ThemeTokens;

const PLUGIN_MANAGER_SECTION_LIST_ITEM_COUNT: usize = 5;
pub const PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX: usize = 3;
const PLUGIN_MANAGER_SECTION_LIST_ESTIMATED_HEIGHT: f32 = 220.0;
const PLUGIN_MANAGER_SECTION_LIST_OVERSCAN: usize = 1;
const PLUGIN_MANAGER_ACTION_ICON_SIZE: f32 = 14.0;
const PLUGIN_MANAGER_TAB_BAR_WIDTH: f32 = 300.0; // Two equal header tabs preserve room for localized labels and badges.
pub const PLUGIN_MANAGER_ROW_ACTION_SIZE: f32 = 28.0;
pub const DEFAULT_PLUGIN_PAGE_SIZE: usize = 10;
const PLUGIN_MANAGER_TW_ALPHA_10: u32 = 0x1a;
const PLUGIN_MANAGER_TW_ALPHA_50: u32 = 0x80;
// Keep legacy panel fills aligned with the shared light-theme card strength.
const PLUGIN_MANAGER_BG_ACTIVE_THEME_ALPHA: u32 = 0x99;
const PLUGIN_MANAGER_BG_ACTIVE_BORDER_HALF_ALPHA: u32 = 0x60;
#[derive(Clone, Copy)]
pub struct PluginPagination {
    pub page: usize,
    pub page_size: usize,
    pub total: usize,
}

impl Default for PluginPagination {
    fn default() -> Self {
        Self {
            page: 0,
            page_size: DEFAULT_PLUGIN_PAGE_SIZE,
            total: 0,
        }
    }
}

impl PluginPagination {
    pub fn range(&mut self, total: usize) -> std::ops::Range<usize> {
        self.total = total;
        self.page = self.page.min(total.saturating_sub(1) / self.page_size);
        let start = self.page * self.page_size;
        start..start.saturating_add(self.page_size).min(total)
    }

    pub fn set_page_size(&mut self, page_size: usize) {
        // Keep the first visible plugin on screen when changing the page size.
        self.page = self.page * self.page_size / page_size;
        self.page_size = page_size;
    }

    pub fn page_count(&self) -> usize {
        self.total.div_ceil(self.page_size).max(1)
    }

    pub fn jump_target(&self, value: &str) -> Option<usize> {
        parse_plugin_page_size(value)
            .filter(|page| *page <= self.page_count())
            .map(|page| page - 1)
    }
}

pub fn parse_plugin_page_size(value: &str) -> Option<usize> {
    value.trim().parse::<usize>().ok().filter(|size| *size > 0)
}
pub fn capabilities_label(i18n: &I18n, entry: &Entry) -> Option<String> {
    let capabilities = entry.capabilities_summary.as_ref()?;
    if capabilities.is_empty() {
        return None;
    }
    Some(
        i18n.t("plugin.registry_capabilities")
            .replace("{{capabilities}}", &capabilities.join(" / ")),
    )
}
pub const PLUGIN_MANAGER_SWITCHER_ID: &str = "plugin-manager-tab-bar";
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PluginManagerTab {
    Installed,
    Marketplace,
}

pub fn tab_index(tab: PluginManagerTab) -> usize {
    match tab {
        PluginManagerTab::Installed => 0,
        PluginManagerTab::Marketplace => 1,
    }
}
pub enum PluginSection {
    Header,
    Divider,
    Actions,
    Content,
    Compatibility,
}
pub struct PluginPage<'a> {
    pub tokens: ThemeTokens,
    pub i18n: &'a I18n,
}
pub struct Listing<'a> {
    pub entry: &'a Entry,
    pub expanded: bool,
    pub installed_version: Option<String>,
    pub update_available: bool,
    pub homepage: Option<String>,
    pub license_url: Option<String>,
    pub failed: bool,
    pub notice: Option<(String, u32)>,
    pub header_action: Option<AnyElement>,
    pub actions: Vec<AnyElement>,
}

const PLUGIN_GRID_CARD_MIN_WIDTH: f32 = 340.0;

pub fn plugin_category_icon_and_color(tokens: &ThemeTokens, tags: &[String]) -> (LucideIcon, u32) {
    let theme = tokens.ui;
    let first = tags.first().map(String::as_str);
    match first {
        Some("remote-connections") => (LucideIcon::Monitor, theme.accent),
        Some("acp") => (LucideIcon::Sparkles, theme.accent),
        Some("language") => (LucideIcon::Code, theme.info),
        Some("host-tools") => (LucideIcon::Activity, theme.success),
        Some("preview") => (LucideIcon::FileText, theme.warning),
        Some("backgrounds") => (LucideIcon::Image, theme.accent),
        Some("host-sources") => (LucideIcon::Server, theme.info),
        Some("workspace") => (LucideIcon::Layers, theme.info),
        Some("utilities") => (LucideIcon::Wrench, theme.text_secondary),
        _ => (LucideIcon::Puzzle, theme.text_muted),
    }
}

pub fn plugin_icon_tile(tokens: &ThemeTokens, icon: LucideIcon, tint: u32) -> Div {
    let theme = tokens.ui;
    if tokens.is_modern_shell() {
        div()
            .flex_none()
            .size(px(36.0))
            .rounded(px(tokens.radii.modern_scaled(9.0, 14.0)))
            .border_1()
            .border_color(plugin_manager_theme_alpha(tint, 0x33))
            .bg(plugin_manager_theme_alpha(tint, 0x1a))
            .flex()
            .items_center()
            .justify_center()
            .child(svg().path(icon.path()).size(px(18.0)).text_color(rgb(tint)))
    } else {
        // Classic uses a crisp neutral framed icon tile rather than a tinted pastel badge.
        div()
            .flex_none()
            .size(px(32.0))
            .rounded(px(tokens.radii.sm))
            .border_1()
            .border_color(rgb(theme.border))
            .bg(rgb(theme.bg_panel))
            .flex()
            .items_center()
            .justify_center()
            .child(svg().path(icon.path()).size(px(16.0)).text_color(rgb(tint)))
    }
}

pub fn plugin_card_container(tokens: &ThemeTokens, has_background: bool) -> Div {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let radius = if modern {
        tokens.radii.lg
    } else {
        tokens.radii.md
    };
    let border = if modern {
        oxideterm_gpui_ui::chrome_seam_color(tokens, has_background)
    } else {
        plugin_manager_classic_border(theme.border, has_background)
    };
    let hover_border = if modern {
        oxideterm_gpui_ui::control_hover_border_color(tokens)
    } else {
        rgb(theme.border_strong)
    };
    let card = div()
        .min_w_0()
        .rounded(px(radius))
        .border_1()
        .border_color(border)
        .bg(plugin_manager_theme_card_bg(theme.bg_card, has_background))
        .hover(move |card| card.border_color(hover_border));
    if modern && !has_background {
        oxideterm_gpui_ui::theme_card_surface_shadow(card, tokens)
    } else {
        card
    }
}

pub fn plugin_inset_details_tray(tokens: &ThemeTokens, has_background: bool) -> Div {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let radius = if modern {
        oxideterm_theme::UiRadii::modern_concentric(tokens.radii.lg, 4.0)
    } else {
        tokens.radii.sm
    };
    div()
        .w_full()
        .min_w_0()
        .rounded(px(radius))
        .border_1()
        .border_color(if modern {
            oxideterm_gpui_ui::hairline_divider_color(tokens, has_background)
        } else {
            plugin_manager_theme_border_half(theme.border, has_background)
        })
        .bg(if modern {
            if has_background {
                plugin_manager_theme_alpha(theme.bg_secondary, 0x73)
            } else {
                rgb(theme.bg_secondary)
            }
        } else {
            plugin_manager_panel_fill(theme.bg_sunken, has_background)
        })
        .when(modern, |tray| tray.px(px(14.0)).py(px(12.0)))
        .when(!modern, |tray| tray.p(px(10.0)))
}

fn plugin_grid_ghost_spacer() -> Div {
    div()
        .flex_1()
        .min_w(px(PLUGIN_GRID_CARD_MIN_WIDTH))
        .flex_basis(relative(0.46))
        .h(px(0.0))
}

use oxideterm_settings::PluginMarketplaceSort;

pub const SORT_ORDERS: [PluginMarketplaceSort; 3] = [
    PluginMarketplaceSort::Name,
    PluginMarketplaceSort::RecentUpdates,
    PluginMarketplaceSort::NewestListings,
];

pub fn plugin_marketplace_sort_label(sort: PluginMarketplaceSort) -> &'static str {
    match sort {
        PluginMarketplaceSort::Name => "plugin.marketplace_sort_name",
        PluginMarketplaceSort::RecentUpdates => "plugin.marketplace_sort_updated",
        PluginMarketplaceSort::NewestListings => "plugin.marketplace_sort_newest",
    }
}

impl PluginPage<'_> {
    pub fn sort_label(&self, sort: PluginMarketplaceSort) -> String {
        self.i18n.t("plugin.marketplace_sort").replace(
            "{{order}}",
            &self.i18n.t(plugin_marketplace_sort_label(sort)),
        )
    }
    pub fn sort_width(&self) -> f32 {
        let labels = SORT_ORDERS.map(|sort| self.sort_label(sort));
        oxideterm_gpui_ui::select::estimate_select_trigger_width(
            &self.tokens,
            self.tokens.metrics.settings_select_width,
            360.0,
            labels.iter().map(String::as_str),
        )
    }
    pub fn icon_input(&self, icon: LucideIcon, input: impl FnOnce(f32) -> AnyElement) -> Div {
        let theme = self.tokens.ui;
        div()
            .relative()
            .min_w(px(0.0))
            .max_w_full()
            .child(input(36.0))
            .child(
                div()
                    .absolute()
                    .left(px(12.0))
                    .top_0()
                    .bottom_0()
                    .flex()
                    .items_center()
                    .child(Self::render_lucide_icon(icon, 16.0, rgb(theme.text_muted))),
            )
    }

    pub fn list_state(compatibility: bool) -> ListState {
        ListState::new(
            PLUGIN_MANAGER_SECTION_LIST_ITEM_COUNT - usize::from(!compatibility),
            ListAlignment::Top,
            Self::spec().overdraw(),
        )
        .measure_all()
    }
    fn spec() -> TauriVirtualListSpec {
        TauriVirtualListSpec::new(
            px(PLUGIN_MANAGER_SECTION_LIST_ESTIMATED_HEIGHT),
            PLUGIN_MANAGER_SECTION_LIST_OVERSCAN,
        )
    }
    pub fn render(
        &self,
        state: ListState,
        has_background: bool,
        scroll: impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static,
        section: impl Fn(PluginSection, &mut App) -> AnyElement + 'static,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let tokens = self.tokens;
        let padding = self.tokens.metrics.settings_content_padding;
        let gap = self.tokens.metrics.settings_page_gap;
        let content_max_width = self.tokens.metrics.settings_content_max_width;
        let count = state.item_count();
        div()
            .id("plugin-manager-scroll")
            .size_full()
            .min_w(px(0.0))
            .bg(plugin_manager_root_bg(theme.bg, has_background))
            .text_color(rgb(theme.text))
            .on_scroll(scroll)
            .child(tauri_virtual_list(
                state,
                Self::spec(),
                move |index, _, cx| {
                    let slot = match index {
                        0 => PluginSection::Header,
                        1 => PluginSection::Divider,
                        2 => PluginSection::Actions,
                        PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX => PluginSection::Content,
                        _ => PluginSection::Compatibility,
                    };
                    let body = if matches!(slot, PluginSection::Divider) {
                        div()
                            .w_full()
                            .h(px(1.0))
                            .bg(if tokens.is_modern_shell() {
                                oxideterm_gpui_ui::hairline_divider_color(&tokens, has_background)
                            } else {
                                rgb(theme.border)
                            })
                            .into_any_element()
                    } else {
                        section(slot, cx)
                    };
                    let mut content = div().w_full().min_w(px(0.0)).px(px(padding)).pb(px(gap));
                    if index == 0 {
                        content = content.pt(px(padding));
                    }
                    if index + 1 == count {
                        content = content.pb(px(padding));
                    }
                    div()
                        .w_full()
                        .min_w(px(0.0))
                        .flex()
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
                },
            ))
            .into_any_element()
    }
    fn render_lucide_icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
        svg()
            .path(icon.path())
            .size(px(size))
            .text_color(color)
            .into_any_element()
    }

    pub fn header(
        &self,
        active_tab: PluginManagerTab,
        previous_tab: PluginManagerTab,
        plugin_count: usize,
        update_count: usize,
        has_background: bool,
        transition: bool,
        description: Option<&str>,
        select: impl Fn(PluginManagerTab, &mut Window, &mut App) + Clone + 'static,
    ) -> AnyElement {
        let installed_label = self.i18n.t("plugin.tab_installed");
        let installed_badge = plugin_count.to_string();
        let marketplace_label = self.i18n.t("plugin.tab_marketplace");
        let marketplace_badge =
            (update_count > 0).then(|| format!("{update_count} {}", self.i18n.t("plugin.updates")));
        let tab_bar_width = oxideterm_gpui_ui::estimate_segmented_control_width(
            &self.tokens,
            PLUGIN_MANAGER_TAB_BAR_WIDTH,
            540.0,
            true,
            [
                (installed_label.as_str(), Some(installed_badge.as_str())),
                (marketplace_label.as_str(), marketplace_badge.as_deref()),
            ],
        );
        let items = vec![
            self.tab_button(
                PluginManagerTab::Installed,
                LucideIcon::Puzzle,
                installed_label,
                Some(installed_badge),
                has_background,
                active_tab,
                select.clone(),
            ),
            self.tab_button(
                PluginManagerTab::Marketplace,
                LucideIcon::Network,
                marketplace_label,
                marketplace_badge,
                has_background,
                active_tab,
                select.clone(),
            ),
        ];
        let active_index = tab_index(active_tab);
        let previous_index = tab_index(previous_tab);
        let tabs = oxideterm_gpui_ui::segmented_control(
            &self.tokens,
            PLUGIN_MANAGER_SWITCHER_ID,
            oxideterm_gpui_ui::SegmentedControlOptions::new(active_index, previous_index, 2)
                .user_transition_active(transition)
                .has_background_image(has_background)
                .compact(tab_bar_width),
            items,
        )
        .into_any_element();
        oxideterm_gpui_ui::page_header(
            &self.tokens,
            self.i18n.t("plugin.manager_title"),
            description.map(|key| self.i18n.t(key)),
            Some(tabs),
        )
        .into_any_element()
    }

    fn tab_button(
        &self,
        tab: PluginManagerTab,
        icon: LucideIcon,
        label: String,
        badge: Option<String>,
        has_background: bool,
        active_tab: PluginManagerTab,
        select: impl Fn(PluginManagerTab, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let active = active_tab == tab;
        let content = div()
            .w_full()
            .py(px(2.0))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.0))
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
            .when_some(badge, |content, badge| {
                content.child(
                    div()
                        .ml(px(4.0))
                        .rounded(px(self.tokens.radii.sm))
                        .border_1()
                        .border_color(if active {
                            rgb(theme.accent)
                        } else {
                            plugin_manager_theme_border_half(theme.border, has_background)
                        })
                        .bg(if active {
                            plugin_manager_theme_alpha(theme.accent, PLUGIN_MANAGER_TW_ALPHA_10)
                        } else {
                            plugin_manager_theme_panel_bg(theme.bg_panel, has_background)
                        })
                        .px(px(6.0))
                        .py(px(2.0))
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .text_color(rgb(if active {
                            theme.accent
                        } else {
                            theme.text_muted
                        }))
                        .child(badge),
                )
            });
        oxideterm_gpui_ui::segmented_control_item_content(
            &self.tokens,
            active,
            content.into_any_element(),
        )
        .font_weight(gpui::FontWeight::MEDIUM)
        .on_mouse_down(MouseButton::Left, move |_, w, cx| select(tab, w, cx))
        .into_any_element()
    }

    pub fn actions(
        &self,
        plugin_count: usize,
        active_count: usize,
        actions: impl FnOnce(Div) -> Div,
    ) -> Div {
        let theme = self.tokens.ui;
        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(self.tokens.spacing.three))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap(px(12.0))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(12.0))
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .text_color(rgb(theme.text_muted))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(Self::render_lucide_icon(
                                        LucideIcon::Puzzle,
                                        16.0,
                                        rgb(theme.accent),
                                    ))
                                    .child(self.i18n.t_count("plugin.footer", plugin_count as u64)),
                            )
                            .child(div().child("·"))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(6.0))
                                    .child(Self::render_lucide_icon(
                                        LucideIcon::CheckCircle,
                                        14.0,
                                        rgb(theme.success),
                                    ))
                                    .child(
                                        self.i18n
                                            .t_count("plugin.active_count", active_count as u64),
                                    ),
                            ),
                    )
                    .child(actions(div().flex().items_center().gap(px(8.0)))),
            )
    }
    pub fn installed(&self, tags: AnyElement, has_background: bool) -> Div {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let radius = if modern {
            self.tokens.radii.lg
        } else {
            self.tokens.radii.md
        };
        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(if modern { 14.0 } else { 12.0 }))
            .min_h(px(260.0))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .rounded(px(radius))
                    .border_1()
                    .border_color(if modern {
                        oxideterm_gpui_ui::hairline_divider_color(&self.tokens, has_background)
                    } else {
                        plugin_manager_classic_border(theme.border, has_background)
                    })
                    .bg(if modern {
                        if has_background {
                            plugin_manager_theme_alpha(theme.bg_secondary, 0x73)
                        } else {
                            rgb(theme.bg_secondary)
                        }
                    } else {
                        plugin_manager_panel_fill(theme.bg_panel, has_background)
                    })
                    .px(px(if modern { 12.0 } else { 10.0 }))
                    .py(px(if modern { 10.0 } else { 8.0 }))
                    .child(tags),
            )
    }
    pub fn empty_installed(
        &self,
        card: Div,
        installed_filter_active: bool,
        description: &str,
        has_background: bool,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        card.child(
            plugin_card_container(&self.tokens, has_background)
                .w_full()
                .min_h(px(200.0))
                .px(px(24.0))
                .py(px(32.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .child(plugin_icon_tile(
                    &self.tokens,
                    if installed_filter_active {
                        LucideIcon::Search
                    } else {
                        LucideIcon::Puzzle
                    },
                    theme.text_muted,
                ))
                .child(
                    div()
                        .text_size(px(self.tokens.metrics.ui_text_sm))
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(rgb(theme.text_heading))
                        .child(self.i18n.t(if installed_filter_active {
                            "plugin.no_search_results"
                        } else {
                            "plugin.empty_title"
                        })),
                )
                .when(!installed_filter_active, |empty| {
                    empty.child(
                        div()
                            .max_w(px(520.0))
                            .text_center()
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .line_height(px(18.0))
                            .text_color(rgb(theme.text_muted))
                            .child(self.i18n.t(description)),
                    )
                }),
        )
        .into_any_element()
    }
    pub fn marketplace(
        &self,
        search: impl IntoElement,
        sort: AnyElement,
        tags: AnyElement,
        updates: Option<AnyElement>,
        has_background: bool,
    ) -> Div {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let radius = if modern {
            self.tokens.radii.lg
        } else {
            self.tokens.radii.md
        };
        div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_col()
            .gap(px(if modern { 14.0 } else { 12.0 }))
            .child(
                div()
                    .w_full()
                    .min_w(px(0.0))
                    .rounded(px(radius))
                    .border_1()
                    .border_color(if modern {
                        oxideterm_gpui_ui::hairline_divider_color(&self.tokens, has_background)
                    } else {
                        plugin_manager_classic_border(theme.border, has_background)
                    })
                    .bg(if modern {
                        if has_background {
                            plugin_manager_theme_alpha(theme.bg_secondary, 0x73)
                        } else {
                            rgb(theme.bg_secondary)
                        }
                    } else {
                        plugin_manager_panel_fill(theme.bg_panel, has_background)
                    })
                    .p(px(if modern { 12.0 } else { 10.0 }))
                    .flex()
                    .flex_col()
                    .gap(px(if modern { 10.0 } else { 8.0 }))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(self.tokens.spacing.two))
                            .child(search)
                            .child(sort)
                            .children(updates),
                    )
                    .child(tags),
            )
    }
    pub fn empty_marketplace(
        &self,
        card: Div,
        icon: LucideIcon,
        message: String,
        color: u32,
        has_background: bool,
    ) -> AnyElement {
        card.child(
            plugin_card_container(&self.tokens, has_background)
                .w_full()
                .min_h(px(180.0))
                .px(px(24.0))
                .py(px(28.0))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(10.0))
                .text_size(px(self.tokens.metrics.ui_text_sm))
                .text_color(rgb(color))
                .child(plugin_icon_tile(&self.tokens, icon, color))
                .child(message),
        )
        .into_any_element()
    }
    pub fn results(
        &self,
        card: Div,
        rows: impl IntoIterator<Item = (bool, AnyElement)>,
        bottom: AnyElement,
    ) -> AnyElement {
        let mut grid = div()
            .w_full()
            .min_w(px(0.0))
            .flex()
            .flex_wrap()
            .items_stretch()
            .gap(px(if self.tokens.is_modern_shell() {
                12.0
            } else {
                10.0
            }));
        let mut unexpanded_run = 0usize;
        for (expanded, element) in rows {
            if expanded {
                if unexpanded_run % 2 == 1 {
                    grid = grid.child(plugin_grid_ghost_spacer());
                }
                unexpanded_run = 0;
                grid = grid.child(element);
            } else {
                unexpanded_run += 1;
                grid = grid.child(element);
            }
        }
        if unexpanded_run % 2 == 1 {
            grid = grid.child(plugin_grid_ghost_spacer());
        }
        card.child(grid).child(bottom).into_any_element()
    }
    fn plugin_tag_label(&self, tag: &str) -> String {
        match tag {
            "language" => self.i18n.t("plugin.marketplace_languages"),
            "preview" => self.i18n.t("plugin.marketplace_previews"),
            "host-tools" => self.i18n.t("plugin.marketplace_tools"),
            "host-sources" => self.i18n.t("plugin.marketplace_sources"),
            "workspace" => self.i18n.t("plugin.marketplace_workspace"),
            "utilities" => self.i18n.t("plugin.marketplace_utilities"),
            "acp" => self.i18n.t("plugin.marketplace_acp"),
            "remote-connections" => self.i18n.t("plugin.marketplace_remote_connections"),
            "backgrounds" => self.i18n.t("plugin.marketplace_backgrounds"),
            _ => tag.to_string(),
        }
    }
    pub fn tags(
        &self,
        tags: Vec<String>,
        tag: &Option<String>,
        select: impl Fn(Option<String>, &mut Window, &mut App) + Clone + 'static,
    ) -> AnyElement {
        let mut filters = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(self.tokens.spacing.two));
        for value in std::iter::once(None).chain(tags.into_iter().map(Some)) {
            let selected = tag == &value;
            let label = value
                .as_deref()
                .map(|tag| self.plugin_tag_label(tag))
                .unwrap_or_else(|| self.i18n.t("plugin.marketplace_all"));
            let select = select.clone();
            filters = filters.child(self.filter(label, selected, move |_, window, cx| {
                select(value.clone(), window, cx);
                cx.stop_propagation()
            }));
        }
        filters.into_any_element()
    }
    pub fn jump_input(
        &self,
        page_count: usize,
        input: AnyElement,
        enabled: bool,
        jump_invalid: bool,
        commit: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(6.0))
            .child(self.i18n.t("plugin.jump_to_page"))
            .child(input)
            .child(
                self.i18n
                    .t("plugin.total_pages")
                    .replace("{{pages}}", &page_count.to_string()),
            )
            .child(self.action(
                LucideIcon::ArrowRight,
                self.i18n.t("plugin.jump_page"),
                !enabled || jump_invalid,
                commit,
            ))
            .when(jump_invalid, |row| {
                row.child(
                    div().text_color(rgb(self.tokens.ui.error)).child(
                        self.i18n
                            .t("plugin.invalid_page_number")
                            .replace("{{pages}}", &page_count.to_string()),
                    ),
                )
            })
            .into_any_element()
    }
    pub fn size_input(
        &self,
        input: AnyElement,
        enabled: bool,
        invalid: bool,
        commit: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.0))
            .child(self.i18n.t("plugin.per_page"))
            .child(input)
            .child(self.action(
                LucideIcon::Check,
                self.i18n.t("plugin.apply_page_size"),
                !enabled || invalid,
                commit,
            ))
            .when(invalid, |row| {
                row.child(
                    div()
                        .text_color(rgb(self.tokens.ui.error))
                        .child(self.i18n.t("plugin.invalid_page_size")),
                )
            })
            .into_any_element()
    }
    pub fn pagination(
        &self,
        total: usize,
        page: usize,
        page_count: usize,
        page_size: usize,
        jump: Option<AnyElement>,
        size: Option<AnyElement>,
        change: impl Fn(usize, &mut Window, &mut App) + Clone + 'static,
    ) -> AnyElement {
        let start = if total == 0 { 0 } else { page * page_size + 1 };
        let end = (page * page_size).saturating_add(page_size).min(total);
        let show_page_nav = page_count > 1;
        let pages = show_page_nav.then(|| {
            let previous_page = change.clone();
            let mut pages = div().flex().flex_wrap().items_center().gap(px(4.0)).child(
                self.action(
                    LucideIcon::ChevronLeft,
                    self.i18n.t("plugin.previous_page"),
                    page == 0,
                    move |_, w, cx| previous_page(page.saturating_sub(1), w, cx),
                )
                .opacity(if page == 0 { 0.45 } else { 1.0 }),
            );
            let mut previous = None;
            for index in (0..page_count).filter(|index| {
                *index == 0 || *index + 1 == page_count || index.abs_diff(page) <= 1
            }) {
                if previous.is_some_and(|previous| index > previous + 1) {
                    pages = pages.child(div().px(px(4.0)).child("…"));
                }
                let go = change.clone();
                pages = pages.child(self.filter(
                    (index + 1).to_string(),
                    index == page,
                    move |_, w, cx| go(index, w, cx),
                ));
                previous = Some(index);
            }
            pages = pages.child(
                self.action(
                    LucideIcon::ChevronRight,
                    self.i18n.t("plugin.next_page"),
                    page + 1 >= page_count,
                    move |_, w, cx| change(page + 1, w, cx),
                )
                .opacity(if page + 1 >= page_count { 0.45 } else { 1.0 }),
            );
            pages.children(jump)
        });
        div()
            .w_full()
            .pt(px(6.0))
            .pb(px(2.0))
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap(px(12.0))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .text_color(rgb(self.tokens.ui.text_muted))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(12.0))
                    .child(
                        div()
                            .font_features(oxideterm_gpui_ui::tabular_nums_features())
                            .child(
                                self.i18n
                                    .t("plugin.page_range")
                                    .replace("{{start}}", &start.to_string())
                                    .replace("{{end}}", &end.to_string())
                                    .replace("{{total}}", &total.to_string()),
                            ),
                    )
                    .children(size),
            )
            .children(pages)
            .into_any_element()
    }
    pub fn filter(
        &self,
        label: String,
        active: bool,
        listener: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        oxideterm_gpui_ui::action_chip(
            &self.tokens,
            label,
            None,
            oxideterm_gpui_ui::ActionChipOptions::new()
                .active(active)
                .font_size(self.tokens.metrics.ui_text_xs),
        )
        .on_mouse_down(MouseButton::Left, listener)
        .into_any_element()
    }
    pub fn listing(&self, data: Listing<'_>, has_background: bool) -> AnyElement {
        let Listing {
            entry,
            expanded,
            installed_version,
            update_available,
            homepage,
            license_url,
            failed,
            notice,
            header_action,
            actions,
        } = data;
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let capabilities = capabilities_label(self.i18n, entry);
        let tags = entry.tags.as_deref().unwrap_or_default();
        let (icon, icon_tint) = plugin_category_icon_and_color(&self.tokens, tags);
        let primary_category = tags.first().map(|tag| self.plugin_tag_label(tag));

        let mut meta_parts = Vec::with_capacity(2);
        if let Some(category) = primary_category {
            meta_parts.push(category);
        }
        if let Some(author) = entry
            .author
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            meta_parts.push(author.to_string());
        }

        let header_meta = div()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .gap(px(if modern { 2.0 } else { 1.0 }))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .truncate()
                    .text_size(px(self.tokens.metrics.ui_text_sm))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(rgb(theme.text_heading))
                    .child(entry.name.clone()),
            )
            .when(!meta_parts.is_empty(), |col| {
                col.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_size(px(11.0))
                        .text_color(rgb(theme.text_muted))
                        .child(meta_parts.join(" · ")),
                )
            });

        let description_block = div()
            .w_full()
            .min_w_0()
            .when(!expanded, |text| text.min_h(px(36.0)).line_clamp(2))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .line_height(px(18.0))
            .text_color(rgb(theme.text_muted))
            .children(entry.description.clone());

        let top_block = div()
            .w_full()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(if modern { 10.0 } else { 8.0 }))
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .items_start()
                    .gap(px(if modern { 12.0 } else { 10.0 }))
                    .child(plugin_icon_tile(&self.tokens, icon, icon_tint))
                    .child(header_meta)
                    .when_some(header_action, |row, action| {
                        row.child(div().flex_none().child(action))
                    }),
            )
            .child(description_block)
            .when_some(notice, |body, (message, color)| {
                body.child(
                    div()
                        .w_full()
                        .rounded(px(self.tokens.radii.sm))
                        .when(!modern, |alert| {
                            alert
                                .border_1()
                                .border_color(plugin_manager_theme_alpha(color, 0x55))
                        })
                        .bg(plugin_manager_theme_alpha(color, 0x14))
                        .px(px(8.0))
                        .py(px(5.0))
                        .text_size(px(11.0))
                        .line_height(px(16.0))
                        .text_color(rgb(color))
                        .child(message),
                )
            })
            .when(failed, |body| {
                body.child(
                    div()
                        .w_full()
                        .rounded(px(self.tokens.radii.sm))
                        .when(!modern, |alert| {
                            alert
                                .border_1()
                                .border_color(plugin_manager_theme_alpha(theme.error, 0x55))
                        })
                        .bg(plugin_manager_theme_alpha(theme.error, 0x14))
                        .px(px(8.0))
                        .py(px(5.0))
                        .text_size(px(11.0))
                        .line_height(px(16.0))
                        .text_color(rgb(theme.error))
                        .child(self.i18n.t("plugin.install_error")),
                )
            });

        let version_upgrade = installed_version
            .as_deref()
            .filter(|version| *version != entry.version.as_str())
            .map(|installed| format!("v{installed} → v{}", entry.version));
        let footer_meta = version_upgrade
            .clone()
            .unwrap_or_else(|| format!("v{}", entry.version));
        let highlight_version = update_available && version_upgrade.is_some();

        let footer_content = div()
            .w_full()
            .min_w_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(10.0))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .text_size(px(11.0))
                    .font_features(oxideterm_gpui_ui::tabular_nums_features())
                    .when(highlight_version, |el| {
                        el.font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.accent))
                    })
                    .when(!highlight_version, |el| {
                        el.text_color(rgb(theme.text_muted))
                    })
                    .child(footer_meta),
            )
            .when(!actions.is_empty(), |row| {
                row.child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .children(actions),
                )
            });

        let footer = if modern {
            footer_content
                .mt(px(12.0))
                .pt(px(10.0))
                .border_t_1()
                .border_color(oxideterm_gpui_ui::hairline_divider_color(
                    &self.tokens,
                    has_background,
                ))
        } else {
            // Classic cards anchor actions in a distinct flush panel footer strip.
            footer_content
                .rounded_b(px((self.tokens.radii.md - 1.0).max(0.0)))
                .border_t_1()
                .border_color(plugin_manager_theme_border_half(
                    theme.border,
                    has_background,
                ))
                .bg(plugin_manager_panel_fill(theme.bg_panel, has_background))
                .px(px(12.0))
                .py(px(8.0))
        };

        let details_tray = expanded.then(|| {
            plugin_inset_details_tray(&self.tokens, has_background)
                .mt(px(if modern { 12.0 } else { 10.0 }))
                .flex()
                .flex_col()
                .gap(px(6.0))
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .line_height(px(self.tokens.metrics.ui_text_xs + 6.0))
                .text_color(rgb(theme.text_muted))
                .child(self.detail(self.i18n.t("plugin.create_plugin_id"), entry.id.clone()))
                .when_some(
                    entry
                        .author
                        .as_deref()
                        .map(str::trim)
                        .filter(|s| !s.is_empty()),
                    |details, author| {
                        details.child(
                            self.detail(self.i18n.t("plugin.detail_author"), author.to_string()),
                        )
                    },
                )
                .child(self.license_detail_row(entry.license.as_deref(), license_url, None))
                .when_some(homepage, |details, homepage| {
                    details.child(
                        self.detail_row(
                            self.i18n.t("plugin.marketplace_homepage"),
                            oxideterm_gpui_ui::button::button_with(
                                &self.tokens,
                                homepage.clone(),
                                oxideterm_gpui_ui::button::ButtonOptions {
                                    variant: oxideterm_gpui_ui::button::ButtonVariant::Link,
                                    size: oxideterm_gpui_ui::button::ButtonSize::Sm,
                                    ..Default::default()
                                },
                            )
                            .h_auto()
                            .px_0()
                            .gap(px(self.tokens.spacing.one))
                            .text_size(px(self.tokens.metrics.ui_text_xs))
                            .child(Self::render_lucide_icon(
                                LucideIcon::ExternalLink,
                                self.tokens.metrics.ui_text_xs,
                                rgb(theme.accent),
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                move |_event, _window, cx| {
                                    cx.open_url(&homepage);
                                    cx.stop_propagation();
                                },
                            ),
                        ),
                    )
                })
                .when_some(capabilities, |details, label| details.child(label))
                .when(
                    entry
                        .tags
                        .as_ref()
                        .is_some_and(|tags| tags.iter().any(|tag| tag == "acp")),
                    |details| {
                        details.child(
                            div()
                                .whitespace_normal()
                                .child(self.i18n.t("plugin.acp_setup_hint")),
                        )
                    },
                )
        });

        let card = plugin_card_container(&self.tokens, has_background)
            .id(format!("plugin-marketplace-row-{}", entry.id))
            .when(expanded, |card| card.w_full().flex_basis(relative(1.0)))
            .when(!expanded, |card| {
                card.flex_1()
                    .min_w(px(PLUGIN_GRID_CARD_MIN_WIDTH))
                    .flex_basis(relative(0.46))
            })
            .flex()
            .flex_col()
            .justify_between();

        if modern {
            card.p(px(15.0))
                .child(top_block)
                .children(details_tray)
                .child(footer)
                .into_any_element()
        } else {
            card.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_1()
                    .px(px(12.0))
                    .pt(px(12.0))
                    .pb(px(10.0))
                    .flex()
                    .flex_col()
                    .child(top_block)
                    .children(details_tray),
            )
            .child(footer)
            .into_any_element()
        }
    }
    pub fn action(
        &self,
        icon: LucideIcon,
        label: String,
        disabled: bool,
        listener: impl Fn(&gpui::MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Div {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let text_color = theme.text_muted;
        let hover_bg = if modern {
            oxideterm_gpui_ui::control_soft_hover_color(&self.tokens)
        } else {
            rgb(theme.bg_hover)
        };
        div()
            .rounded(px(if modern {
                self.tokens.radii.md
            } else {
                self.tokens.radii.md
            }))
            .border_1()
            .border_color(if modern {
                oxideterm_gpui_ui::control_border_color(&self.tokens)
            } else {
                rgb(theme.border)
            })
            .bg(rgb(theme.bg_card))
            .px(px(12.0))
            .py(px(6.0))
            .flex()
            .items_center()
            .gap(px(6.0))
            .text_size(px(self.tokens.metrics.ui_text_xs))
            .text_color(rgb(if disabled {
                theme.text_muted
            } else {
                text_color
            }))
            .cursor(if disabled {
                CursorStyle::Arrow
            } else {
                CursorStyle::PointingHand
            })
            .when(!disabled, |button| {
                button
                    .hover(move |button| button.bg(hover_bg))
                    .on_mouse_down(MouseButton::Left, listener)
            })
            .child(Self::render_lucide_icon(
                icon,
                PLUGIN_MANAGER_ACTION_ICON_SIZE,
                rgb(if disabled {
                    theme.text_muted
                } else {
                    text_color
                }),
            ))
            .child(label)
    }
    pub fn license(
        &self,
        license: Option<&str>,
        license_url: Option<String>,
        notices_url: Option<String>,
    ) -> AnyElement {
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(self.tokens.spacing.three))
            .child(
                self.i18n.t("plugin.license_label").replace(
                    "{{license}}",
                    license
                        .map(str::trim)
                        .filter(|license| !license.is_empty())
                        .unwrap_or(&self.i18n.t("plugin.license_not_declared")),
                ),
            )
            .children(
                [
                    (license_url, "plugin.view_license"),
                    (notices_url, "plugin.third_party_licenses"),
                ]
                .into_iter()
                .filter_map(|(url, label)| {
                    url.map(|url| {
                        oxideterm_gpui_ui::button::button_with(
                            &self.tokens,
                            self.i18n.t(label),
                            oxideterm_gpui_ui::button::ButtonOptions {
                                variant: oxideterm_gpui_ui::button::ButtonVariant::Link,
                                size: oxideterm_gpui_ui::button::ButtonSize::Sm,
                                ..Default::default()
                            },
                        )
                        .h_auto()
                        .px_0()
                        .text_size(px(self.tokens.metrics.ui_text_xs))
                        .on_mouse_down(
                            MouseButton::Left,
                            move |_event, _window, cx| {
                                cx.open_url(&url);
                                cx.stop_propagation();
                            },
                        )
                    })
                }),
            )
            .into_any_element()
    }

    pub fn license_detail_row(
        &self,
        license: Option<&str>,
        license_url: Option<String>,
        notices_url: Option<String>,
    ) -> AnyElement {
        let template = self.i18n.t("plugin.license_label");
        let label = template
            .split("{{license}}")
            .next()
            .unwrap_or("")
            .trim()
            .trim_end_matches([':', '：'])
            .trim()
            .to_string();
        let license_value = license
            .map(str::trim)
            .filter(|license| !license.is_empty())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| self.i18n.t("plugin.license_not_declared"));
        let links: Vec<AnyElement> = [
            (license_url, "plugin.view_license"),
            (notices_url, "plugin.third_party_licenses"),
        ]
        .into_iter()
        .filter_map(|(url, key)| {
            url.map(|url| {
                oxideterm_gpui_ui::button::button_with(
                    &self.tokens,
                    self.i18n.t(key),
                    oxideterm_gpui_ui::button::ButtonOptions {
                        variant: oxideterm_gpui_ui::button::ButtonVariant::Link,
                        size: oxideterm_gpui_ui::button::ButtonSize::Sm,
                        ..Default::default()
                    },
                )
                .h_auto()
                .px_0()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .on_mouse_down(MouseButton::Left, move |_event, _window, cx| {
                    cx.open_url(&url);
                    cx.stop_propagation();
                })
                .into_any_element()
            })
        })
        .collect();
        let value = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(self.tokens.spacing.two))
            .child(license_value)
            .children(links);
        self.detail_row(label, value)
    }

    pub fn detail_row(&self, label: impl Into<String>, value: impl IntoElement) -> AnyElement {
        let theme = self.tokens.ui;
        let modern = self.tokens.is_modern_shell();
        let label = label.into();
        div()
            .flex()
            .items_baseline()
            .gap(px(if modern { 12.0 } else { 16.0 }))
            .child(
                div()
                    .w(px(if modern { 76.0 } else { 72.0 }))
                    .flex_shrink_0()
                    .font_weight(if modern {
                        gpui::FontWeight::NORMAL
                    } else {
                        gpui::FontWeight::MEDIUM
                    })
                    .text_color(rgb(if modern { theme.text_muted } else { theme.text }))
                    .child(label),
            )
            .child(
                div()
                    .min_w(px(0.0))
                    .flex_1()
                    .when(modern, |el| el.text_color(rgb(theme.text)))
                    .child(value),
            )
            .into_any_element()
    }

    pub fn detail(&self, label: impl Into<String>, value: String) -> AnyElement {
        self.detail_row(label, value)
    }
}
fn plugin_manager_root_bg(color: u32, has_background: bool) -> Rgba {
    if has_background {
        plugin_manager_palette_alpha(0x000000, 0x00)
    } else {
        rgb(color)
    }
}

// Tauri switches bg-theme-* surfaces to alpha-backed colors under
// data-bg-active; these helpers keep that contract centralized for native.
fn plugin_manager_theme_panel_bg(color: u32, has_background: bool) -> Rgba {
    plugin_manager_theme_card_bg(color, has_background)
}

pub fn plugin_manager_panel_fill(color: u32, has_background: bool) -> Rgba {
    plugin_manager_theme_panel_bg(color, has_background)
}

fn plugin_manager_theme_card_bg(color: u32, has_background: bool) -> Rgba {
    oxideterm_gpui_ui::surface::color_for_background(
        color,
        has_background,
        PLUGIN_MANAGER_BG_ACTIVE_THEME_ALPHA,
    )
}

pub fn plugin_manager_classic_border(color: u32, has_background: bool) -> Rgba {
    oxideterm_gpui_ui::surface::color_for_background(
        color,
        has_background,
        PLUGIN_MANAGER_BG_ACTIVE_BORDER_HALF_ALPHA,
    )
}

pub fn plugin_manager_theme_border_half(color: u32, has_background: bool) -> Rgba {
    oxideterm_gpui_ui::surface::color_for_background_or_alpha(
        color,
        has_background,
        PLUGIN_MANAGER_BG_ACTIVE_BORDER_HALF_ALPHA,
        PLUGIN_MANAGER_TW_ALPHA_50,
    )
}

fn plugin_manager_theme_alpha(color: u32, alpha: u32) -> Rgba {
    rgba((color << 8) | alpha)
}

fn plugin_manager_palette_alpha(color: u32, alpha: u32) -> Rgba {
    rgba((color << 8) | alpha)
}
