//! Both hosts reserve space for the assistant and the same overflow menu.
//! Native window controls and tool activation remain with the host.
use super::{RailEntry, ToolOrder, separator_height};
use gpui::{prelude::*, *};
use oxideterm_gpui_ui::{
    modal::popover_backdrop,
    motion::popover_zoom_enter,
    select::{
        select_option_action, select_option_highlighted, select_overlay_popup_with_max_height,
        select_separator,
    },
};
use oxideterm_i18n::I18n;
use oxideterm_theme::ThemeTokens;

pub struct ToolRail<'a> {
    pub order: ToolOrder,
    pub tokens: &'a ThemeTokens,
    pub header_height: f32,
    pub inset: f32,
    pub edge_inset: f32,
    pub lock_visible: bool,
}

impl ToolRail<'_> {
    fn effective_separator_height(&self) -> f32 {
        let modern_sep_pad = if self.tokens.is_modern_shell() {
            6.0
        } else {
            0.0
        };
        separator_height(self.tokens.metrics) + modern_sep_pad
    }

    pub fn visible_count(&self, window: &Window) -> usize {
        let m = self.tokens.metrics;
        let row = m.activity_icon_size + m.activity_icon_gap;
        let lock = if self.lock_visible {
            row + self.tokens.spacing.two * 2.0
        } else {
            0.0
        };
        self.order.visible_tool_count(
            f32::from(window.viewport_size().height) - self.header_height - self.inset - lock,
            row,
            self.effective_separator_height(),
        )
    }

    pub fn overflow(&self, window: &Window) -> &[RailEntry] {
        self.order.overflow_entries(self.visible_count(window))
    }

    pub fn column(
        &self,
        window: &Window,
        assistant: AnyElement,
        available: bool,
        separator: impl Fn() -> Div,
        mut button: impl FnMut(Option<RailEntry>) -> AnyElement,
    ) -> AnyElement {
        let mut column = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .pt(px(self.inset))
            .when(self.order.assistant, |col| col.child(assistant));
        if available {
            let slot = |button: AnyElement| {
                div()
                    .flex_none()
                    .mb(px(self.tokens.metrics.activity_icon_gap))
                    .child(button)
            };
            let modern = self.tokens.is_modern_shell();
            let group_sep = || {
                let sep = separator();
                if modern {
                    div().py(px(3.0)).child(sep).into_any_element()
                } else {
                    sep.into_any_element()
                }
            };
            let count = self.visible_count(window);
            if self.order.assistant && (!self.order.entries.is_empty()) {
                column = column.child(group_sep());
            }
            for (index, entry) in self.order.entries.iter().take(count).enumerate() {
                if self.order.has_separator_before(index) {
                    column = column.child(group_sep());
                }
                column = column.child(slot(button(Some(*entry))));
            }
            if count < self.order.entries.len() {
                column = column.child(slot(button(None)));
            }
        }
        column.into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn menu<H: 'static>(
        &self,
        window: &Window,
        i18n: &I18n,
        highlighted: RailEntry,
        scroll: &ScrollHandle,
        swapped: bool,
        motion_id: impl Into<ElementId>,
        active: impl Fn(RailEntry) -> bool,
        select: impl Fn(&mut H, Option<RailEntry>, &mut Window, &mut Context<H>) + Copy + 'static,
        cx: &Context<H>,
    ) -> Option<AnyElement> {
        let count = self.visible_count(window);
        let overflow = self.order.overflow_entries(count);
        let highlighted = if overflow.contains(&highlighted) {
            highlighted
        } else {
            *overflow.first()?
        };
        let max_height = (f32::from(window.viewport_size().height) - 24.)
            .min(self.tokens.metrics.ui_select_max_height);
        let mut popup = select_overlay_popup_with_max_height(self.tokens, 220., max_height)
            .id("context-tools-menu")
            .track_scroll(scroll);
        for (index, &entry) in overflow.iter().enumerate() {
            let option = select_option_action(
                select_option_highlighted(
                    self.tokens,
                    self.order.entry_label(entry, i18n),
                    active(entry),
                    highlighted == entry,
                ),
                false,
                false,
                cx.listener(move |host, _, window, cx| {
                    select(host, Some(entry), window, cx);
                    cx.stop_propagation();
                }),
            );
            let abs_index = count + index;
            popup = popup.child(
                div()
                    .when(
                        index > 0
                            && (self.order.has_separator_before(abs_index)
                                || abs_index == self.order.visible_prefix),
                        |row| row.child(select_separator(self.tokens)),
                    )
                    .child(option),
            );
        }
        let metrics = self.tokens.metrics;
        let top = self.header_height
            + self.inset
            + self.order.tool_stack_height(
                count,
                metrics.activity_icon_size + metrics.activity_icon_gap,
                self.effective_separator_height(),
            );
        let dismiss =
            move |host: &mut H, _: &MouseDownEvent, w: &mut Window, cx: &mut Context<H>| {
                select(host, None, w, cx);
                cx.stop_propagation();
                cx.notify();
            };
        let edge = px(metrics.activity_bar_width + self.edge_inset + 4.0);
        Some(
            popover_backdrop()
                .on_mouse_down(MouseButton::Left, cx.listener(dismiss))
                .on_mouse_down(MouseButton::Right, cx.listener(dismiss))
                .child(deferred(
                    anchored()
                        .anchor(if swapped {
                            Corner::TopLeft
                        } else {
                            Corner::TopRight
                        })
                        .position(point(
                            if swapped {
                                edge
                            } else {
                                window.viewport_size().width - edge
                            },
                            px(top),
                        ))
                        .position_mode(AnchoredPositionMode::Window)
                        .snap_to_window_with_margin(px(8.0))
                        .child(popover_zoom_enter(
                            self.tokens,
                            motion_id,
                            div().child(popup),
                            -6.0,
                            point(0.5, 0.0),
                        )),
                ))
                .into_any_element(),
        )
    }
}
