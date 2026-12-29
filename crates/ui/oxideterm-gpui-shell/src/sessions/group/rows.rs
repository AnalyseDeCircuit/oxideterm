//! Host/user headers and per-connection labels share the same geometry in
//! virtual native lists and the browser. Selection and activation belong to the host.
use crate::{
    chrome::mix_rgb,
    sessions::tree::{
        self, SESSION_ROW_SELECTED_BG_ALPHA, SESSION_TREE_CHILD_ICON_SIZE, SESSION_TREE_ICON_SIZE,
        session_row_accent_bar,
    },
};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    disclosure_motion::DisclosureMotions,
    icons::LucideIcon,
    tree::{TreeGuideMetrics, tree_guide_child},
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

fn glyph(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
    svg()
        .path(icon.path())
        .size(px(size))
        .text_color(color)
        .into_any_element()
}

pub struct GroupHeader<'a> {
    pub id: &'a str,
    pub user_level: bool,
    pub label: &'a str,
    pub connection_name: Option<&'a str>,
    pub expanded: bool,
    pub focused: bool,
    pub selected: bool,
    pub privacy_mode: bool,
}
impl GroupHeader<'_> {
    pub fn render(
        self,
        tokens: &ThemeTokens,
        i18n: &I18n,
        toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Stateful<Div> {
        let group = self;
        let GroupHeader {
            id,
            expanded,
            focused,
            selected: in_selection,
            privacy_mode,
            ..
        } = group;
        let theme = tokens.ui;
        let text_size = tokens.metrics.ui_text_xs;
        let meta_text_size = tokens.metrics.ui_text_2xs;
        let label = i18n.t(if expanded {
            "settings_view.tool_use_collapse"
        } else {
            "settings_view.tool_use_expand"
        });
        let toggle = div()
            .id(SharedString::from(format!("session-group-toggle-{id}")))
            .w(px(12.0))
            .h(px(20.0))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .role(gpui::Role::Button)
            .aria_label(label)
            .focusable()
            .tab_stop(true)
            .focus_visible(move |style| style.border_1().border_color(rgb(theme.accent)))
            .on_click(toggle)
            .child(oxideterm_gpui_ui::motion::animated_chevron(
                tokens,
                (
                    SharedString::from(format!("session-group-chevron-{id}")),
                    expanded as usize,
                ),
                svg()
                    .path(LucideIcon::ChevronRight.path())
                    .size(px(12.0))
                    .text_color(rgb(theme.text_muted)),
                expanded,
            ))
            .into_any_element();
        let icon_selector = format!("session-header-icon-{}", id);
        let title_selector = format!("session-header-title-{}", id);
        // Highlight the group header fill only when collapsed (hiding the active
        // child) or part of a batch selection; the icon still indicates focus.
        let header = tree::node_row(
            tokens,
            (focused && !expanded) || in_selection,
            in_selection,
            tree::node_height(tokens),
        )
        .id(SharedString::from(format!("session-group-header-{id}")))
        .child(toggle)
        .child(
            div()
                .ml(px(6.0))
                .w(px(14.0))
                .flex_none()
                .flex()
                .items_center()
                .justify_center()
                .debug_selector(move || icon_selector)
                // Tab ownership lights the host/user group icon too.
                .child(glyph(
                    if group.user_level {
                        LucideIcon::UserRound
                    } else {
                        LucideIcon::Server
                    },
                    SESSION_TREE_ICON_SIZE,
                    if focused {
                        rgb(theme.accent)
                    } else {
                        rgb(theme.text_muted)
                    },
                )),
        );
        if group.user_level {
            let group_label = if privacy_mode {
                "•••".to_string()
            } else {
                group.label.to_owned()
            };
            let masked_connection_name = group.connection_name.map(|name| {
                if privacy_mode {
                    oxideterm_gpui_ui::mask_display_name(name, None)
                } else {
                    name.to_owned()
                }
            });
            header
                .child(
                    div()
                        .ml(px(6.0))
                        .min_w(px(0.0))
                        .flex_1()
                        .truncate()
                        .text_size(px(text_size))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(rgb(theme.text))
                        .debug_selector(move || title_selector)
                        .child(group_label),
                )
                .when_some(masked_connection_name, |header, connection_name| {
                    header.child(
                        div()
                            .ml(px(6.0))
                            .min_w(px(0.0))
                            .truncate()
                            .text_size(px(meta_text_size))
                            .text_color(rgb(theme.text_muted))
                            .debug_selector(|| "session-group-connection-name".to_string())
                            .child(connection_name),
                    )
                })
        } else {
            let host_color = mix_rgb(theme.text, theme.text_muted, 0.2);
            let host_label = if privacy_mode {
                oxideterm_gpui_ui::mask_endpoint(group.label)
            } else {
                group.label.to_owned()
            };
            header.child(
                div()
                    .ml(px(6.0))
                    .min_w(px(0.0))
                    .flex_1()
                    .truncate()
                    .text_size(px(text_size))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(rgb(host_color))
                    .debug_selector(move || title_selector)
                    .child(host_label),
            )
        }
    }
}
pub struct MemberLabel<'a> {
    pub id: &'a str,
    pub member_title: String,
    pub member_port_text: String,
    pub route: Option<String>,
    pub mono_font_family: SharedString,
    pub in_selection: bool,
    pub owns_active_tab: bool,
    pub dot_color: u32,
}
impl MemberLabel<'_> {
    pub fn render(self, tokens: &ThemeTokens) -> Stateful<Div> {
        let Self {
            id,
            member_title,
            member_port_text,
            route,
            mono_font_family,
            in_selection,
            owns_active_tab,
            dot_color,
        } = self;
        let theme = tokens.ui;
        let item_height = tree::item_height(tokens);
        let text_size = tokens.metrics.ui_text_xs;
        let meta_text_size = tokens.metrics.ui_text_2xs;
        let icon_selector = format!("session-group-member-icon-{}", id);
        let title_selector = format!("session-group-member-title-{}", id);
        let port_selector = format!("session-group-member-port-{}", id);
        let route_selector = format!("session-group-member-route-{}", id);
        let lead_icon = if route.is_some() {
            LucideIcon::Network
        } else {
            LucideIcon::Server
        };
        let icon_color = if owns_active_tab {
            rgb(theme.accent)
        } else {
            rgb(theme.text_muted)
        };
        div()
            .id(SharedString::from(format!("session-group-member-{id}")))
            .group("session-node-row")
            .relative()
            .when(in_selection, |row| {
                row.bg(rgba((theme.accent << 8) | SESSION_ROW_SELECTED_BG_ALPHA))
                    .child(session_row_accent_bar(theme))
            })
            .w_full()
            .min_w_0()
            .pl(px(6.0))
            .pr(px(8.0))
            .flex()
            .flex_col()
            .child(
                div()
                    .h(px(item_height))
                    .w_full()
                    .flex()
                    .items_center()
                    .gap(px(6.0))
                    .child(
                        div()
                            .w(px(14.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .debug_selector(move || icon_selector)
                            .child(glyph(lead_icon, SESSION_TREE_CHILD_ICON_SIZE, icon_color)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_size(px(text_size))
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(rgb(theme.text))
                            .debug_selector(move || title_selector)
                            .child(member_title),
                    )
                    .child(
                        div()
                            .flex_none()
                            .debug_selector(move || port_selector)
                            .child(oxideterm_gpui_ui::monospace_datum(
                                tokens,
                                member_port_text,
                                Some(mono_font_family),
                                oxideterm_gpui_ui::MonospaceDatumOptions::new(
                                    oxideterm_gpui_ui::MonospaceDatumTone::Muted,
                                )
                                .text_size(meta_text_size),
                            )),
                    )
                    .child(tree::status_dot(dot_color)),
            )
            .when_some(route, |row, route| {
                row.child(
                    div()
                        .h(px(item_height))
                        .w_full()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(6.0))
                        .child(
                            div()
                                .w(px(14.0))
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(glyph(
                                    LucideIcon::ArrowDownRight,
                                    SESSION_TREE_CHILD_ICON_SIZE,
                                    rgb(theme.text_muted),
                                )),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .text_size(px(meta_text_size))
                                .text_color(rgb(theme.text_muted))
                                .debug_selector(move || route_selector)
                                .child(route),
                        ),
                )
            })
    }
}

#[allow(clippy::too_many_arguments)]
pub fn user_row<T>(
    tokens: &ThemeTokens,
    motions: &DisclosureMotions,
    id: &str,
    expanded: bool,
    depth: usize,
    is_last: bool,
    header: AnyElement,
    members: &[T],
    mut render: impl FnMut(&T, usize, &[bool]) -> (Option<AnyElement>, Vec<AnyElement>),
) -> AnyElement {
    let motion_key = format!("session-group:{id}:children");
    let mut items = Vec::new();
    if motions.retained(&motion_key, expanded) {
        let multiple = members.len() > 1;
        for (index, member) in members.iter().enumerate() {
            let last = index + 1 == members.len();
            let rails = [!is_last, !last];
            let depth = if multiple { 3 } else { 2 };
            let (label, commands) = render(member, depth, &rails[..depth - 1]);
            if let Some(label) = label {
                items.push(tree_guide_child(
                    tokens,
                    TreeGuideMetrics::session_tree(),
                    2,
                    &rails[..1],
                    last,
                    label,
                ));
            }
            items.extend(commands);
        }
    }
    let mut container = div().w_full().flex().flex_col().child(tree_guide_child(
        tokens,
        TreeGuideMetrics::session_tree(),
        depth,
        &[],
        is_last,
        header,
    ));
    if !items.is_empty() {
        // The inner id makes the rendered option stack observable in tests
        // without depending on a private cache key.
        container = container.child(
            motions.render(
                &motion_key,
                tokens,
                div().w_full().flex().flex_col().child(
                    div()
                        .id(SharedString::from(format!("session-group-options-{}", id)))
                        .debug_selector(|| "session-group-options".to_string())
                        .w_full()
                        .pt(px(2.0))
                        .flex()
                        .flex_col()
                        .gap(px(2.0))
                        .children(items)
                        .into_any_element(),
                ),
                None,
            ),
        );
    }
    container.into_any_element()
}
