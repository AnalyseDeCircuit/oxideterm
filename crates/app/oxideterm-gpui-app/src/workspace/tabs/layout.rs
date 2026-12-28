use super::*;
use oxideterm_gpui_shell::tabs::geometry::{TabStripLayout, TabStripState};

pub(super) struct MeasuredTab<'a> {
    pub tab: &'a Tab,
    pub returning: bool,
    pub title: String,
    pub activity: Option<&'a oxideterm_terminal::signals::Activity>,
    pub activity_badge: Option<oxideterm_gpui_shell::tabs::strip::TabActivityBadge>,
    pub reconnect: Option<(NodeId, ReconnectProgress)>,
}

impl WorkspaceApp {
    pub(super) fn tab_program<'a>(
        &'a self,
        tab: &Tab,
        cx: &'a App,
    ) -> Option<&'a oxideterm_terminal::signals::Activity> {
        if self.privacy_mode || self.app_lock.locked {
            return None;
        }
        let pane = self
            .tab_host
            .read(cx)
            .panes()
            .get(&tab.active_pane_id?)?
            .read(cx);
        let activity = &pane.program_activity;
        (!activity.records.is_empty() || !activity.contexts.is_empty()).then_some(activity)
    }

    pub(super) fn tab_strip_layout(&self, window: &Window, cx: &App) -> TabStripLayout {
        let right = self.tab_host.read(cx).right_focused();
        self.measure_tab_strip(right, &self.group_strip(right).read(cx).state, window, cx)
    }
    fn return_pointer_x(
        &self,
        right: bool,
        state: &TabStripState,
        cx: &App,
    ) -> Option<(TabId, f32)> {
        let drag = self.detached_tab_return_drag.filter(|drag| drag.active)?;
        if right
            && (!self.two_groups_visible(cx) || !self.tab_host.read(cx).group_eligible(drag.tab_id))
        {
            return None;
        }
        let point = gpui::point(px(drag.current_screen_x), px(drag.current_screen_y));
        let local = point - self.tab_strip_window_origin?;
        let bounds = state.scroll_handle.bounds();
        if !bounds.contains(&local)
            || (!drag.native_window_move && drag.source_bounds.contains(&point))
        {
            return None;
        }
        Some((
            drag.tab_id,
            f32::from(local.x - bounds.left() - state.scroll_handle.offset().x),
        ))
    }

    pub(super) fn detached_return_destination(
        &self,
        window: &Window,
        cx: &App,
    ) -> Option<(bool, usize)> {
        [false, true].into_iter().find_map(|right| {
            let state = &self.group_strip(right).read(cx).state;
            self.return_pointer_x(right, state, cx)?;
            let index = self
                .measure_tab_strip(right, state, window, cx)
                .return_index()?;
            Some((right, index))
        })
    }

    pub(super) fn measure_tab_strip(
        &self,
        right: bool,
        state: &TabStripState,
        window: &Window,
        cx: &App,
    ) -> TabStripLayout {
        self.measure_strip_with(right, state, window, cx, |_| {})
    }

    pub(super) fn measure_strip_with(
        &self,
        right: bool,
        state: &TabStripState,
        window: &Window,
        cx: &App,
        mut visit: impl FnMut(MeasuredTab<'_>),
    ) -> TabStripLayout {
        let font =
            settings_ui_font_family(&self.settings_store.settings().appearance.ui_font_family);
        let mut measure = |tab: &Tab, returning: bool| {
            let reconnect = self.reconnect_node_id_for_tab(tab, cx).and_then(|node| {
                self.workspace_runtime
                    .read(cx)
                    .reconnect_active_progress(&node)
                    .map(|job| (node, job))
            });
            let controls = reconnect
                .as_ref()
                .map_or(self.tokens.metrics.tab_close_button_size, |(_, job)| {
                    self.tab_reconnect_controls_width(state, job, window)
                });
            let title = self.tab_display_title(tab);
            let activity = self.tab_program(tab, cx);
            let activity_badge = activity
                .and_then(|activity| {
                    oxideterm_gpui_terminal::activity::indicator(activity, &self.tokens)
                })
                .map(|ind| oxideterm_gpui_shell::tabs::strip::TabActivityBadge {
                    icon: ind.icon,
                    color: ind.color,
                    progress: ind.progress,
                    attention: ind.attention,
                });
            let gap = if self.tokens.is_modern_shell() {
                4.0
            } else {
                self.tokens.metrics.tab_gap
            };
            let controls = controls
                + if reconnect.is_none() {
                    activity_badge.map_or(0.0, |badge| badge.layout_width() + gap)
                } else {
                    0.0
                };
            let has_color_tag = self.tab_host.read(cx).tab_color(tab.id).is_some();
            let width = state.natural_width(
                &title,
                controls,
                has_color_tag,
                font.clone(),
                &self.tokens,
                window,
            );
            visit(MeasuredTab {
                tab,
                returning,
                title,
                activity,
                activity_badge,
                reconnect,
            });
            width
        };
        let returning = self
            .return_pointer_x(right, state, cx)
            .and_then(|(id, x)| Some((id, measure(self.tab_by_id(id, cx)?, true), x)));
        state.layout(
            self.tab_host
                .read(cx)
                .group_tabs(right)
                .map(|(_, tab)| (tab.id, measure(tab, false))),
            returning,
            &self.tokens,
            cx.background_executor().now(),
        )
    }
}
