use super::*;
use oxideterm_gpui_shell::tabs::geometry::{TabStripLayout, TabStripState};

impl WorkspaceApp {
    pub(super) fn tab_strip_layout(&self, window: &Window, cx: &App) -> TabStripLayout {
        let right = self.tab_host.read(cx).right_focused();
        self.measure_tab_strip(right, &self.group_strip(right).read(cx).state, window, cx)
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
                &self.tab_display_title(tab),
                controls,
                font,
                &self.tokens,
                window,
            )
        };
        let returning = self
            .detached_tab_return_drag
            .filter(|drag| {
                drag.active && self.tab_host.read(cx).in_right_group(drag.tab_id) == right
            })
            .and_then(|drag| {
                let bounds = self.main_window_tabbar_drop_bounds?;
                if !bounds.contains(&gpui::point(
                    px(drag.current_screen_x),
                    px(drag.current_screen_y),
                )) {
                    return None;
                }
                let tab = self.tab_by_id(drag.tab_id, cx)?;
                Some((
                    tab.id,
                    width(tab),
                    drag.current_screen_x
                        - f32::from(bounds.left() + state.scroll_handle.offset().x),
                ))
            });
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
