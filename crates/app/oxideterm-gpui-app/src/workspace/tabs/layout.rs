use super::*;
use oxideterm_gpui_shell::tabs::geometry::{TabStripLayout, TabStripState};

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

    pub(super) fn strip_title(&self, tab: &Tab, cx: &App) -> String {
        let mut title = self.tab_display_title(tab);
        if let Some(activity) = self.tab_program(tab, cx) {
            title.insert_str(0, &oxideterm_gpui_terminal::activity::badge(activity));
        }
        title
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
        let width = |tab: &Tab| {
            let metrics = self.tokens.metrics;
            let font =
                settings_ui_font_family(&self.settings_store.settings().appearance.ui_font_family);
            let controls = self
                .reconnect_node_id_for_tab(tab, cx)
                .and_then(|node| {
                    self.workspace_runtime
                        .read(cx)
                        .reconnect_active_progress(&node)
                })
                .map_or(metrics.tab_close_button_size, |job| {
                    self.tab_reconnect_controls_width(state, &job, window)
                });
            state.natural_width(
                &self.strip_title(tab, cx),
                controls,
                font,
                &self.tokens,
                window,
            )
        };
        let returning = self
            .return_pointer_x(right, state, cx)
            .and_then(|(id, x)| Some((id, width(self.tab_by_id(id, cx)?), x)));
        state.layout(
            self.tab_host
                .read(cx)
                .group_tabs(right)
                .map(|(_, tab)| (tab.id, width(tab))),
            returning,
            &self.tokens,
            cx.background_executor().now(),
        )
    }
}
