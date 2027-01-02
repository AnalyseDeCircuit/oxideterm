use super::*;
use crate::SettingsTabIcon;
use gpui::{MouseButton, MouseDownEvent, MouseMoveEvent};
use gpui::{Rgba, svg};
use oxideterm_gpui_ui::{
    button::{ButtonRadius, IconButtonOptions, icon_button},
    entity_row::{EntityListRowOptions, entity_list_row},
    scroll::vertical_scrollbar_layer,
    separator::{SeparatorOrientation, separator},
};

const SETTINGS_NAVIGATION_ID: &str = "settings-navigation";

pub(crate) fn render_icon(icon: &'static str, size: f32, color: Rgba) -> AnyElement {
    svg()
        .path(icon)
        .size(px(size))
        .text_color(color)
        .into_any_element()
}

fn panel_background(frame: &SettingsSurfaceFrame, color: u32) -> Rgba {
    if frame.has_background {
        rgba((color << 8) | oxideterm_gpui_ui::theme_glass_card_background_alpha(&frame.tokens))
    } else {
        rgb(color)
    }
}

pub(crate) fn tab_icon(tab: SettingsTab) -> &'static str {
    match tab.icon() {
        SettingsTabIcon::BookOpen => "lucide/book-open.svg",
        SettingsTabIcon::Code2 => "lucide/code-2.svg",
        SettingsTabIcon::HardDrive => "lucide/hard-drive.svg",
        SettingsTabIcon::HelpCircle => "lucide/help-circle.svg",
        SettingsTabIcon::Key => "lucide/key.svg",
        SettingsTabIcon::Keyboard => "lucide/keyboard.svg",
        SettingsTabIcon::Monitor => "lucide/monitor.svg",
        SettingsTabIcon::Network => "lucide/network.svg",
        SettingsTabIcon::Radio => "lucide/radio.svg",
        SettingsTabIcon::Shield => "lucide/shield.svg",
        SettingsTabIcon::SlidersHorizontal => "lucide/sliders-horizontal.svg",
        SettingsTabIcon::Sparkles => "lucide/sparkles.svg",
        SettingsTabIcon::Square => "lucide/square.svg",
        SettingsTabIcon::Terminal => "lucide/terminal.svg",
        SettingsTabIcon::WandSparkles => "lucide/wand-sparkles.svg",
        SettingsTabIcon::WifiOff => "lucide/wifi-off.svg",
    }
}

fn settings_nav_item_index(groups: &[Vec<SettingsTab>], tab: SettingsTab) -> Option<usize> {
    let mut item_index = 0;
    for (group_index, group) in groups.iter().enumerate() {
        if group_index > 0 {
            item_index += 1;
        }
        for candidate in group {
            if *candidate == tab {
                return Some(item_index);
            }
            item_index += 1;
        }
    }
    None
}

fn settings_nav_vertical_offset(
    scroll_handle: &ScrollHandle,
    source_index: usize,
    target_index: usize,
) -> Option<f32> {
    let source_bounds = scroll_handle.bounds_for_item(source_index)?;
    let target_bounds = scroll_handle.bounds_for_item(target_index)?;
    Some(f32::from(source_bounds.origin.y - target_bounds.origin.y))
}

pub(super) struct SearchPanel<'a> {
    pub query: &'a str,
    pub input: Option<AnyElement>,
    pub results: Vec<&'a SettingsSearchResult>,
}

pub(super) struct Sidebar<'a, T> {
    pub state: &'a NavigationState,
    pub owner: WeakEntity<T>,
    pub active_tab: SettingsTab,
    pub dispatch: Rc<dyn Fn(SettingsSurfaceRequest, &mut Window, &mut App)>,
    pub desktop_toolbar: bool,
}

impl<T: SettingsRouteOwner> Sidebar<'_, T> {
    fn action(
        &self,
        request: impl Fn() -> SettingsSurfaceRequest + 'static,
    ) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
        let dispatch = self.dispatch.clone();
        move |_, window, cx| {
            dispatch(request(), window, cx);
            cx.stop_propagation();
        }
    }

    fn nav_button(
        &self,
        frame: &SettingsSurfaceFrame,
        icon: &'static str,
        icon_size: f32,
        icon_color: Rgba,
        options: IconButtonOptions,
        tooltip: String,
        id: &'static str,
        flex_none: bool,
        on_click: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        if !self.desktop_toolbar {
            return oxideterm_gpui_ui::button::icon_button_with_tooltip(
                &frame.tokens,
                icon,
                icon_size,
                icon_color,
                options,
                tooltip,
                id,
                flex_none,
                on_click,
            );
        }
        let move_dispatch = self.dispatch.clone();
        let leave_dispatch = self.dispatch.clone();
        let moved = tooltip.clone();
        icon_button(
            &frame.tokens,
            render_icon(icon, icon_size, icon_color),
            options,
        )
        .id((gpui::ElementId::from(id), tooltip.clone()))
        .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
            move_dispatch(
                SettingsSurfaceRequest::Tooltip(moved.clone(), Some(event.position)),
                window,
                cx,
            );
        })
        .on_hover(move |hovering: &bool, window, cx| {
            if !hovering {
                leave_dispatch(
                    SettingsSurfaceRequest::Tooltip(tooltip.clone(), None),
                    window,
                    cx,
                );
            }
        })
        .on_mouse_down(MouseButton::Left, on_click)
        .when(flex_none, |button| button.flex_none())
        .into_any_element()
    }

    pub(super) fn render(
        &self,
        frame: &SettingsSurfaceFrame,
        search: Option<SearchPanel<'_>>,
    ) -> AnyElement {
        let theme = frame.tokens.ui;
        let settings_search_open = search.is_some();
        let settings_nav_scroll = self.state.nav_scroll.clone();
        let settings_nav_width = frame.tokens.metrics.settings_nav_width;
        let navigation_groups = &frame.groups;
        let sidebar_active = self.state.sidebar_active.clone();
        let mut nav = div()
            .capture_any_mouse_down(move |_, _, _| sidebar_active.set(true))
            .w(px(settings_nav_width))
            .min_w(px(settings_nav_width))
            .max_w(px(settings_nav_width))
            .h_full()
            .flex_none()
            .overflow_hidden()
            // Mirrors Tauri's `min-h-0` settings sidebar contract: the title
            // stays fixed and the tab list owns vertical overflow instead of
            // forcing the sidebar to grow with every added settings category.
            .min_h(px(0.0))
            .flex()
            .flex_col()
            .pb_4()
            // The enclosing `tab_canvas_surface` already paints the uniform
            // base tint when a background image is active; keeping the nav
            // column transparent preserves the sidebar seam and leaves card
            // budget for the active selection pill.
            .bg(if frame.has_background {
                rgba(0x00000000)
            } else if frame.tokens.is_modern_shell() {
                rgb(theme.bg_secondary)
            } else {
                rgb(theme.shell_bg())
            })
            .border_r_1()
            .border_color(if frame.tokens.is_modern_shell() || frame.has_background {
                // Use `border_strong` rather than 11% `hairline_divider_color`: on light
                // palettes under frosted glass, transparent nav + 11% `theme.border`
                // collapses to ~4 RGB contrast and disappears completely.
                rgba((theme.border_strong << 8) | if frame.has_background { 0x66 } else { 0x80 })
            } else {
                rgba((theme.border << 8) | 0x45)
            });

        nav = nav.child(
            div()
                .flex_none()
                .w_full()
                .min_w_0()
                .h(px(48.0))
                .px(px(16.0))
                .gap_2()
                .when(!settings_search_open, |header| header.mb(px(8.0)))
                .flex()
                .items_center()
                .justify_between()
                .when(!frame.tokens.is_modern_shell(), |header| {
                    header
                        .border_b_1()
                        .border_color(rgba((theme.border << 8) | 0x45))
                })
                .text_size(px(frame.tokens.metrics.ui_text_sm))
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(rgb(theme.text_heading))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .child(frame.i18n.t("settings_view.title")),
                )
                .child(
                    div()
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            self.nav_button(
                                frame,
                                "lucide/search.svg",
                                15.0,
                                rgb(if settings_search_open {
                                    theme.accent
                                } else {
                                    theme.text_muted
                                }),
                                IconButtonOptions {
                                    background: settings_search_open
                                        .then(|| panel_background(frame, theme.bg_active)),
                                    hover_background: Some(rgb(theme.bg_hover)),
                                    ..IconButtonOptions::opaque_toolbar(28.0, ButtonRadius::Sm)
                                },
                                frame.i18n.t("settings_view.search.open"),
                                "settings-search",
                                true,
                                self.action(|| SettingsSurfaceRequest::ToggleSearch),
                            ),
                        )
                        .when(self.desktop_toolbar, |toolbar| {
                            toolbar.child(self.nav_button(
                                frame,
                                "lucide/list-tree.svg",
                                15.0,
                                rgb(theme.text_muted),
                                IconButtonOptions {
                                    hover_background: Some(rgb(theme.bg_hover)),
                                    ..IconButtonOptions::opaque_toolbar(28.0, ButtonRadius::Sm)
                                },
                                frame.i18n.t("settings_view.navigation_editor.open"),
                                "settings-navigation-editor",
                                true,
                                self.action(|| SettingsSurfaceRequest::OpenNavigationEditor),
                            ))
                        }),
                ),
        );

        if let Some(search) = search {
            return nav
                .child(self.render_settings_search_panel(frame, search))
                .into_any_element();
        }

        let mut list = div()
            .id("settings-nav-scroll")
            .size_full()
            .min_w_0()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&settings_nav_scroll)
            // Keep enough inner inset for the active card's rounded shadow
            // (6px blur, +2px vertical offset) on the first, last, and side edges.
            .px(px(10.0))
            .pt(px(4.0))
            .pb(px(6.0))
            .flex()
            .flex_col();

        for (group_index, group) in navigation_groups.iter().enumerate() {
            if group_index > 0 {
                let divider = if frame.tokens.is_modern_shell() || frame.has_background {
                    div().h(px(1.0)).w_full().bg(rgba(
                        (theme.border_strong << 8) | if frame.has_background { 0x45 } else { 0x55 },
                    ))
                } else {
                    separator(&frame.tokens, SeparatorOrientation::Horizontal)
                };
                list = list.child(div().flex_none().py_2().child(divider));
            }
            for tab in group {
                list = list.child(self.render_settings_nav_item(
                    frame,
                    *tab,
                    navigation_groups,
                    &settings_nav_scroll,
                ));
            }
        }

        nav.child(
            div()
                .w_full()
                .min_w_0()
                .flex_1()
                .min_h(px(0.0))
                .overflow_hidden()
                .relative()
                .child(list)
                .child(vertical_scrollbar_layer(
                    "settings-nav-scrollbar",
                    &settings_nav_scroll,
                )),
        )
        .into_any_element()
    }

    fn render_settings_nav_item(
        &self,
        frame: &SettingsSurfaceFrame,
        tab: SettingsTab,
        navigation_groups: &[Vec<SettingsTab>],
        settings_nav_scroll: &ScrollHandle,
    ) -> AnyElement {
        let theme = frame.tokens.ui;
        let active = self.active_tab == tab;
        let nav_item_index = settings_nav_item_index(navigation_groups, tab);
        let navigation_groups_for_click = navigation_groups.to_vec();
        let transition_scroll_handle = settings_nav_scroll.clone();
        let tokens = frame.tokens;
        let owner = self.owner.clone();
        let modern = frame.tokens.is_modern_shell();
        let selection_surface = active.then(|| {
            let pill_bg = if frame.has_background {
                if modern {
                    if theme.is_light() {
                        rgba(0xffffffb8)
                    } else {
                        rgba(0xffffff1a)
                    }
                } else {
                    panel_background(frame, theme.bg_card)
                }
            } else if modern && !theme.is_light() {
                rgb(theme.bg_elevated)
            } else {
                rgb(theme.bg_card)
            };
            let pill_border = if frame.has_background {
                rgba((theme.border_strong << 8) | if theme.is_light() { 0x70 } else { 0x58 })
            } else if modern {
                rgba((theme.border_strong << 8) | if theme.is_light() { 0x88 } else { 0x78 })
            } else {
                rgba((theme.border << 8) | 0xb3)
            };
            let surface = div()
                .absolute()
                .inset_0()
                .rounded(px(frame.tokens.radii.md))
                .border_1()
                .border_color(pill_border)
                .bg(pill_bg);
            let surface = if frame.has_background {
                surface
            } else if modern {
                surface.shadow(oxideterm_gpui_ui::surface::modern_pill_shadow(
                    &frame.tokens,
                ))
            } else {
                oxideterm_gpui_ui::theme_card_surface_shadow(surface, &frame.tokens)
            };

            match nav_item_index {
                Some(index) => self.state.motion.render_vertical(
                    SETTINGS_NAVIGATION_ID,
                    index,
                    &frame.tokens,
                    surface,
                ),
                None => surface.into_any_element(),
            }
        });
        let a11y_owner = owner.clone();
        nav_row(&frame.tokens, &frame.i18n, tab, active, selection_surface)
            .on_a11y_action(gpui::AccessibleAction::Click, move |_, window, cx| {
                let _ = a11y_owner.update(cx, |this, cx| {
                    this.select_tab(tab, window, cx);
                });
            })
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    let active_tab = this.active_tab(cx);
                    if active_tab != tab
                        && let Some(source) =
                            settings_nav_item_index(&navigation_groups_for_click, active_tab)
                        && let Some(target) =
                            settings_nav_item_index(&navigation_groups_for_click, tab)
                    {
                        let offset =
                            settings_nav_vertical_offset(&transition_scroll_handle, source, target);
                        this.animate_route(SETTINGS_NAVIGATION_ID, &tokens, target, offset, cx);
                    }
                    this.select_tab(tab, window, cx);
                });
                cx.stop_propagation();
            })
            .into_any_element()
    }

    fn render_settings_search_panel(
        &self,
        frame: &SettingsSurfaceFrame,
        SearchPanel {
            query,
            input,
            results,
        }: SearchPanel<'_>,
    ) -> AnyElement {
        // The navigation surface already owns its image tint.
        let search_input = div()
            .w_full()
            .min_w_0()
            .flex_none()
            .h(px(36.0))
            .px_3()
            .flex()
            .items_center()
            .gap(px(frame.tokens.spacing.one))
            .border_b_1()
            .border_color(frame.divider)
            .bg(rgba(0x00000000))
            .children(input)
            .when(!query.is_empty(), |input| {
                input.child(self.nav_button(
                    frame,
                    "lucide/x.svg",
                    13.0,
                    rgb(frame.tokens.ui.text_muted),
                    IconButtonOptions {
                        hover_background: Some(rgb(frame.tokens.ui.bg_hover)),
                        ..IconButtonOptions::opaque_toolbar(28.0, ButtonRadius::Sm)
                    },
                    frame.i18n.t("settings_view.search.clear"),
                    "settings-search-clear",
                    true,
                    self.action(|| SettingsSurfaceRequest::ClearSearch),
                ))
            });
        let result_scroll = self.state.search_scroll.clone();
        let mut result_list = div()
            .id("settings-search-results-scroll")
            .size_full()
            .min_w_0()
            .min_h(px(0.0))
            .overflow_y_scroll()
            .track_scroll(&result_scroll)
            .pt_3()
            .px_2()
            .pb_3()
            .flex()
            .flex_col()
            .gap(px(2.0));

        if query.trim().is_empty() || results.is_empty() {
            let message_key = if query.trim().is_empty() {
                "settings_view.search.hint"
            } else {
                "settings_view.search.no_results"
            };
            result_list = result_list.child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_1()
                    .min_h(px(120.0))
                    .px_3()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_2()
                    .text_size(px(frame.tokens.metrics.ui_text_sm))
                    .text_color(rgb(frame.tokens.ui.text_muted))
                    .child(render_icon(
                        "lucide/search.svg",
                        20.0,
                        rgb(frame.tokens.ui.text_muted),
                    ))
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .child(frame.i18n.t(message_key)),
                    ),
            );
        } else {
            for result in results {
                let tab = result.tab;
                let action_result = result.clone();
                let row = entity_list_row(
                    &frame.tokens,
                    EntityListRowOptions::new()
                        .compact()
                        .has_background_image(frame.has_background),
                    Some(
                        render_icon(tab_icon(tab), 16.0, rgb(frame.tokens.ui.accent))
                            .into_any_element(),
                    ),
                    div()
                        .min_w(px(0.0))
                        .truncate()
                        .text_size(px(frame.tokens.metrics.ui_text_sm))
                        .text_color(rgb(frame.tokens.ui.text))
                        .child(result.label.clone())
                        .into_any_element(),
                    Some(
                        div()
                            .min_w(px(0.0))
                            .truncate()
                            .text_size(px(frame.tokens.metrics.ui_text_xs))
                            .text_color(rgb(frame.tokens.ui.text_muted))
                            .child(result.breadcrumb.clone())
                            .into_any_element(),
                    ),
                    Vec::new(),
                    Vec::new(),
                )
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    self.action(move || {
                        SettingsSurfaceRequest::SearchResult(action_result.clone())
                    }),
                );
                result_list = result_list.child(row);
            }
        }

        div()
            .w_full()
            .min_w_0()
            .flex_1()
            .min_h(px(0.0))
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(search_input)
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .relative()
                    .child(result_list)
                    .child(vertical_scrollbar_layer(
                        "settings-search-results-scrollbar",
                        &result_scroll,
                    )),
            )
            .into_any_element()
    }
}

pub(super) fn nav_row(
    tokens: &ThemeTokens,
    i18n: &I18n,
    tab: SettingsTab,
    active: bool,
    selection_surface: Option<AnyElement>,
) -> gpui::Stateful<gpui::Div> {
    let theme = tokens.ui;
    let label = i18n.t(tab.label_key());
    div()
        .id(SharedString::from(format!("settings-nav-{}", tab.id())))
        .role(gpui::Role::Tab)
        .aria_label(label.clone())
        .aria_selected(active)
        // Keep selection and hover surfaces stable when the settings
        // window has spare vertical space. Do not clip overflow on the row
        // itself: `nav_motion.render_vertical` slides `selection_surface`
        // across sibling rows from the previous tab's y-offset, while the
        // label child truncates horizontal text independently.
        .h(px(tokens.metrics.ui_button_lg_height))
        .w_full()
        .min_w_0()
        .flex_none()
        .mb(px(4.0))
        .px_3()
        .relative()
        .flex()
        .items_center()
        .gap(px(10.0))
        .rounded(px(tokens.radii.md))
        .bg(rgba(0x00000000))
        .text_size(px(tokens.metrics.ui_text_sm))
        .font_weight(if active {
            gpui::FontWeight::MEDIUM
        } else {
            gpui::FontWeight::NORMAL
        })
        .text_color(rgb(if active {
            theme.text_heading
        } else {
            theme.text
        }))
        .cursor_pointer()
        .hover(move |item| {
            if active {
                item
            } else {
                item.bg(rgba((theme.bg_hover << 8) | 0x80))
            }
        })
        .when_some(selection_surface, |item, surface| item.child(surface))
        .child(div().flex_none().child(render_icon(
            tab_icon(tab),
            18.0,
            rgb(if active {
                theme.accent
            } else {
                theme.text_secondary
            }),
        )))
        .child(div().min_w(px(0.0)).flex_1().truncate().child(label))
}
