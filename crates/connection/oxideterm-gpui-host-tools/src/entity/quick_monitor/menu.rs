use super::*;
use gpui::{Corner, KeyDownEvent, anchored, deferred};
use oxideterm_gpui_ui::select::{
    OpenSelectKey, open_select_key, select_option_action, select_option_highlighted,
    select_overlay_popup_with_max_height,
};
use oxideterm_settings::HostToolOverrides;

pub(super) struct Menu {
    pub(super) focus: FocusHandle,
    previous: Option<FocusHandle>,
    highlighted: usize,
    scroll: ScrollHandle,
}

impl QuickMonitor {
    pub(super) fn open_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self
            .frame
            .host
            .read(cx)
            .channel_ready(&self.frame.connection_id)
        {
            return;
        }
        let focus = cx.focus_handle();
        self.frame.host.update(cx, |host, _| {
            if let HostBackend::Desktop(desktop) = &mut host.backend {
                desktop.quick_monitor_focus = Some(focus.downgrade());
            }
        });
        self.menu = Some(Menu {
            focus: focus.clone(),
            previous: window.focused(cx),
            highlighted: 0,
            scroll: ScrollHandle::new(),
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    pub(super) fn close_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.menu.take() {
            if menu.focus.is_focused(window) {
                if let Some(previous) = menu.previous {
                    window.focus(&previous, cx);
                } else {
                    window.blur(cx);
                }
            }
            cx.notify();
        }
    }

    fn choices() -> impl Iterator<Item = QuickMonitorAction> {
        [
            QuickMonitorAction::Enabled(None),
            QuickMonitorAction::Interval(None),
        ]
        .into_iter()
        .chain(
            oxideterm_settings::MONITOR_SAMPLING_INTERVAL_PRESETS
                .into_iter()
                .map(|secs| QuickMonitorAction::Interval(Some(secs))),
        )
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.menu else { return };
        match open_select_key(
            &event.keystroke.key,
            menu.highlighted,
            Self::choices().count(),
        ) {
            Some(OpenSelectKey::Dismiss) => self.close_menu(window, cx),
            Some(OpenSelectKey::Highlight(index)) => {
                menu.highlighted = index;
                // Account for the separator inserted between the enable-default and interval choices.
                menu.scroll
                    .scroll_to_item(if index == 0 { 0 } else { index + 1 });
                cx.notify();
            }
            Some(OpenSelectKey::Activate(index)) => {
                if let Some(action) = Self::choices().nth(index) {
                    self.dispatch(action, window, cx);
                }
            }
            None => {}
        }
        window.prevent_default();
        cx.stop_propagation();
    }

    pub(super) fn popup(
        &self,
        menu: &Menu,
        preferences: &HostToolOverrides,
        window: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let tokens = &self.frame.tokens;
        let i18n = &self.frame.i18n;
        let defaults = &self.frame.defaults;
        let max_height = (f32::from(window.viewport_size().height) - 16.)
            .min(tokens.metrics.ui_select_max_height);
        let mut popup = select_overlay_popup_with_max_height(tokens, 252., max_height)
            .id("terminal-quick-monitor-menu")
            .debug_selector(|| "terminal-quick-monitor-menu".into())
            .occlude()
            .track_focus(&menu.focus)
            .track_scroll(&menu.scroll)
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down_out(cx.listener(|this, _, window, cx| this.close_menu(window, cx)));
        let inherit = |value| {
            i18n_replace(
                i18n,
                "sidebar.host_tools_polling.inherit_value",
                &[("value", value)],
            )
        };
        let modern = tokens.is_modern_shell();
        for (index, action) in Self::choices().enumerate() {
            if index == 1 {
                popup = popup.child(div().w_full().my(px(3.0)).h(px(1.0)).bg(if modern {
                    oxideterm_gpui_ui::hairline_divider_color(tokens, false)
                } else {
                    rgb(tokens.ui.border)
                }));
            }
            let (label, selected) = match action {
                QuickMonitorAction::Enabled(_) => (
                    inherit(i18n.t(if defaults.quick_monitor_enabled {
                        "common.enabled"
                    } else {
                        "common.disabled"
                    })),
                    preferences.get(HostToolId::QuickMonitor).enabled.is_none(),
                ),
                QuickMonitorAction::Interval(secs) => (
                    secs.map(|secs| interval_label(i18n, secs))
                        .unwrap_or_else(|| {
                            inherit(interval_label(
                                i18n,
                                defaults.monitor_sampling_interval_secs,
                            ))
                        }),
                    preferences.get(HostToolId::Monitor).interval_secs == secs,
                ),
                QuickMonitorAction::Open => unreachable!(),
            };
            popup = popup.child(select_option_action(
                select_option_highlighted(tokens, label, selected, menu.highlighted == index),
                false,
                false,
                cx.listener(move |this, _, window, cx| {
                    this.dispatch(action, window, cx);
                    cx.stop_propagation();
                }),
            ));
        }
        div()
            .absolute()
            .right_0()
            .bottom(px(28.))
            .child(deferred(
                anchored()
                    .anchor(Corner::BottomRight)
                    .snap_to_window_with_margin(px(8.))
                    .child(oxideterm_gpui_ui::motion::popover_zoom_enter(
                        tokens,
                        "terminal-quick-monitor-menu-motion",
                        div().child(popup),
                        6.0,
                        gpui::point(1.0, 1.0),
                    )),
            ))
            .into_any_element()
    }
}
