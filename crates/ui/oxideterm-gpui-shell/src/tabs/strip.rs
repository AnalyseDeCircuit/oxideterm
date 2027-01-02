use super::{TabColor, geometry::*};
use gpui::{
    AnimationExt, AnyElement, App, Context, CursorStyle, MouseButton, MouseDownEvent,
    MouseMoveEvent, Pixels, Point, Rgba, ScrollEvent, Window, div, prelude::*, px, rgb, rgba, svg,
};
use oxideterm_gpui_ui::{
    icons::LucideIcon,
    motion::{MotionDuration, MotionPhase, lerp, phase_spring},
};
use oxideterm_theme::ThemeTokens;
use oxideterm_workspace::TabId;
use std::rc::Rc;

#[cfg(test)]
mod tests;

pub enum ShellTabRequest {
    Select(TabId),
    CloseTab { tab: TabId, select_first: bool },
    Reorder(TabId, usize),
    NewTab,
    ContextMenu(TabId, Point<Pixels>),
    Detach(TabDragState),
    ShowTitle(TabId, String, Point<Pixels>),
    HideTitle(TabId),
    LeadingEdgeChanged,
    DragChanged,
    CancelDrag(TabId),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TabActivityBadge {
    pub icon: LucideIcon,
    pub color: u32,
    pub progress: Option<u8>,
    pub attention: bool,
}

impl TabActivityBadge {
    /// Width occupied by this compact pill in logical pixels (excluding outer flex gap).
    pub fn layout_width(self) -> f32 {
        match self.progress {
            Some(p) => {
                let digits = if p >= 100 {
                    3.0
                } else if p >= 10 {
                    2.0
                } else {
                    1.0
                };
                // 5px left/right padding + 10.5px icon + 3px gap + tabular digits + "%"
                10.0 + 10.5 + 3.0 + (digits + 1.0) * 6.4 + 2.0
            }
            None => 18.0,
        }
    }
}

pub struct TabVisual {
    pub progress: Option<(Option<u8>, u32)>,
    pub activity: Option<TabActivityBadge>,
    pub title: String,
    pub tooltip: Option<String>,
    pub icon: AnyElement,
    pub status: Option<AnyElement>,
    pub env_color: Option<TabColor>,
    pub bell: bool,
    pub unread: bool,
    pub closeable: bool,
    pub draggable: bool,
    pub detachable: bool,
}
impl TabVisual {
    pub fn color(tokens: &ThemeTokens, active: bool, bell: bool, unread: bool) -> Rgba {
        rgb(if active {
            tokens.ui.text_heading
        } else if bell {
            tokens.ui.warning
        } else if unread {
            tokens.ui.success
        } else {
            tokens.ui.text_muted
        })
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TabStripPlacement {
    /// Merged into the top Modern titlebar row over transparent matte chrome.
    Titlebar,
    /// Standalone top window chrome row (Zen mode or hidden-titlebar fallback),
    /// flanked by traffic lights and sidebar toggles on the same matte surface.
    WindowChrome,
    /// Mounted inside the rounded Modern workbench sheet (e.g. split tab groups).
    Sheet,
}

pub struct TabStripFrame {
    pub tokens: ThemeTokens,
    pub layout: TabStripLayout,
    /// In measured item order, including return placeholders and exit snapshots.
    pub visuals: Vec<TabVisual>,
    pub active: Option<TabId>,
    pub supports_detach: bool,
    pub background: Rgba,
    pub divider: Rgba,
    pub active_background: Rgba,
    pub idle_background: Rgba,
    pub translucent: bool,
    pub placement: TabStripPlacement,
    pub leading_margin: f32,
    pub filler: Option<AnyElement>,
    pub quick_actions: Option<AnyElement>,
    pub quick_actions_width: f32,
}
type FrameSource = dyn Fn(&TabStripState, &Window, &mut App) -> Option<TabStripFrame>;
type Dispatch = dyn Fn(ShellTabRequest, &mut Window, &mut App);

/// Hosts with split targets can claim a drag outside the strip before native detach.
pub enum TabContentDrop<'a> {
    Probe(&'a mut TabDragState, &'a MouseMoveEvent),
    Commit(TabId, Point<Pixels>),
}
type ContentDrop = dyn Fn(TabContentDrop<'_>, &mut Window, &mut App) -> bool;

pub struct MeasuredTabStrip {
    content_drop: Option<Rc<ContentDrop>>,
    pub state: TabStripState,
    frame: Box<FrameSource>,
    dispatch: Rc<Dispatch>,
    scrollbar_hovered: bool,
    scrollbar_grab: Option<f32>,
    content_width: f32,
    painted_layout: Option<Rc<TabStripLayout>>,
    painted_active: Option<(TabId, f32, f32)>,
}

impl MeasuredTabStrip {
    pub fn new(
        frame: impl Fn(&TabStripState, &Window, &mut App) -> Option<TabStripFrame> + 'static,
        dispatch: impl Fn(ShellTabRequest, &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            state: TabStripState::default(),
            frame: Box::new(frame),
            dispatch: Rc::new(dispatch),
            scrollbar_hovered: false,
            scrollbar_grab: None,
            content_width: 0.,
            painted_layout: None,
            painted_active: None,
            content_drop: None,
        }
    }

    /// True when the strip is at its leading scroll edge and not actively dragging.
    pub fn leading_edge_settled(&self) -> bool {
        let scroll_x = f32::from(-self.state.scroll_handle.offset().x);
        scroll_x <= 1.0 && !self.state.drag.as_ref().is_some_and(|drag| drag.active)
    }

    /// Visible interior horizontal span `(left, right)` of the active tab in
    /// window coordinates (excluding the tab's own 1px left/right borders and
    /// clipped to the strip viewport), used to open the workbench top rim
    /// cleanly beneath a merged titlebar tab.
    pub fn active_tab_opening_span(&self) -> Option<(f32, f32)> {
        if self.state.drag.as_ref().is_some_and(|drag| drag.active) {
            return None;
        }
        let (active_id, left_gutter, right_gutter) = self.painted_active?;
        let viewport = self.state.scroll_handle.bounds();
        if viewport.size.width <= px(0.0) {
            return None;
        }
        let layout = self.painted_layout.as_ref()?;
        let tab = layout.bounds(active_id)?;
        let scroll_x = f32::from(self.state.scroll_handle.offset().x);
        let vp_left = f32::from(viewport.origin.x);
        let vp_right = f32::from(viewport.right());
        let tab_left = vp_left + tab.start + left_gutter + scroll_x;
        let tab_right = vp_left + tab.end - right_gutter + scroll_x;
        let open_left = (tab_left + 1.0).max(vp_left);
        let open_right = (tab_right - 1.0).min(vp_right);
        (open_right > open_left).then_some((open_left, open_right))
    }

    pub fn live_tab_at(&self, position: Point<Pixels>) -> Option<TabId> {
        let viewport = self.state.scroll_handle.bounds();
        if !viewport.contains(&position) {
            return None;
        }
        self.painted_layout.as_ref()?.live_tab_at(f32::from(
            position.x - viewport.origin.x - self.state.scroll_handle.offset().x,
        ))
    }

    pub fn displayed_tab_width(&self, id: TabId) -> Option<f32> {
        self.painted_layout
            .as_ref()?
            .bounds(id)
            .map(|b| b.end - b.start)
    }

    pub fn with_content_drop(
        mut self,
        handler: impl Fn(TabContentDrop<'_>, &mut Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.content_drop = Some(Rc::new(handler));
        self
    }

    fn pointer_capture(
        &self,
        layout: Rc<TabStripLayout>,
        height: f32,
        cx: &Context<Self>,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        let dispatch = self.dispatch.clone();
        let drop_target = self.content_drop.clone();
        gpui::canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                let (owner, dispatch, drop_target, layout) = (
                    owner.clone(),
                    dispatch.clone(),
                    drop_target.clone(),
                    layout.clone(),
                );
                let (up_owner, up_dispatch, up_drop) =
                    (owner.clone(), dispatch.clone(), drop_target.clone());
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Capture {
                        return;
                    }
                    let Some(strip) = owner.upgrade() else { return };
                    if strip.read(cx).scrollbar_grab.is_some() {
                        strip.update(cx, |strip, cx| strip.drag_scrollbar(event, window, cx));
                        cx.stop_propagation();
                        return;
                    }
                    let Some(mut drag) = strip.read(cx).state.drag.clone() else {
                        return;
                    };
                    if event.pressed_button != Some(MouseButton::Left) {
                        strip.update(cx, |strip, cx| {
                            strip.state.drag = None;
                            cx.notify()
                        });
                        dispatch(ShellTabRequest::CancelDrag(drag.tab_id), window, cx);
                    } else {
                        let dx = f32::from(event.position.x) - drag.start_x;
                        let dy = f32::from(event.position.y) - drag.start_y;
                        let over = dx.hypot(dy) > TAB_DRAG_THRESHOLD_PX
                            && drop_target.as_ref().is_some_and(|target| {
                                target(TabContentDrop::Probe(&mut drag, event), window, cx)
                            });
                        let changed = strip.update(cx, |strip, cx| {
                            let changed = drag.update(
                                event.position,
                                &layout,
                                &strip.state.scroll_handle,
                                height,
                                over,
                            );
                            strip.state.drag = Some(drag);
                            if changed {
                                cx.notify()
                            }
                            changed
                        });
                        if changed {
                            dispatch(ShellTabRequest::DragChanged, window, cx)
                        }
                    }
                    cx.stop_propagation();
                });
                window.on_mouse_event(move |event: &gpui::MouseUpEvent, phase, window, cx| {
                    if phase != gpui::DispatchPhase::Capture || event.button != MouseButton::Left {
                        return;
                    }
                    let Some(strip) = up_owner.upgrade() else {
                        return;
                    };
                    if strip.read(cx).scrollbar_grab.is_some() {
                        strip.update(cx, |strip, cx| strip.finish_scrollbar(cx));
                        cx.stop_propagation();
                        return;
                    }
                    if strip.read(cx).state.drag.is_none() {
                        return;
                    }
                    let drag = strip.update(cx, |strip, cx| {
                        cx.notify();
                        strip.state.drag.take().unwrap()
                    });
                    let claimed = drag.active
                        && up_drop.as_ref().is_some_and(|target| {
                            target(
                                TabContentDrop::Commit(
                                    drag.tab_id,
                                    event.position + window.bounds().origin,
                                ),
                                window,
                                cx,
                            )
                        });
                    if !claimed && let Some(request) = drag.release() {
                        up_dispatch(request, window, cx)
                    }
                    up_dispatch(ShellTabRequest::DragChanged, window, cx);
                    cx.stop_propagation()
                });
            },
        )
        .absolute()
        .into_any_element()
    }

    fn scrollbar_geometry(&self) -> Option<TabbarScrollbarGeometry> {
        let bounds = self.state.scroll_handle.bounds();
        let width = f32::from(bounds.size.width);
        let max = (self.content_width - width).max(0.);
        calculate_tabbar_scrollbar_geometry(
            f32::from(bounds.left()),
            width,
            max,
            self.state.offset(max),
        )
    }
    fn scroll_to(&self, next: f32, max: f32, window: &Window, cx: &mut Context<Self>) {
        let settled = self.leading_edge_settled();
        self.state.set_offset(next, max);
        if settled != self.leading_edge_settled() {
            // The host measures the strip when joining the leading tab to the sheet.
            // Release this listener's entity lease before handing control back.
            let dispatch = self.dispatch.clone();
            window.defer(cx, move |window, cx| {
                dispatch(ShellTabRequest::LeadingEdgeChanged, window, cx);
            });
        }
        cx.notify();
    }

    fn scroll_thumb(
        &self,
        x: f32,
        g: TabbarScrollbarGeometry,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(grab) = self.scrollbar_grab {
            let left = x - g.viewport_left - grab;
            self.scroll_to(
                tabbar_scroll_x_for_thumb_left(left, g),
                g.max_scroll,
                window,
                cx,
            );
        }
    }
    fn drag_scrollbar(&mut self, event: &MouseMoveEvent, window: &Window, cx: &mut Context<Self>) {
        if self.scrollbar_grab.is_none() {
            return;
        }
        if let Some(g) = self.scrollbar_geometry().filter(|_| event.dragging()) {
            self.scroll_thumb(f32::from(event.position.x), g, window, cx);
            cx.stop_propagation();
        } else {
            self.finish_scrollbar(cx)
        }
    }
    pub fn finish_scrollbar(&mut self, cx: &mut Context<Self>) {
        if self.scrollbar_grab.take().is_some() {
            cx.notify()
        }
    }

    fn scrollbar(&self, tokens: &ThemeTokens, trailing: f32, cx: &mut Context<Self>) -> AnyElement {
        let Some(geometry) = self.scrollbar_geometry() else {
            return div().into_any_element();
        };
        let scrollbar_dragging = self.scrollbar_grab.is_some();
        let emphasized = scrollbar_dragging || self.scrollbar_hovered;
        let idle_color = rgba((tokens.ui.text_muted << 8) | TABBAR_SCROLLBAR_ALPHA);
        let active_color = if scrollbar_dragging {
            rgb(tokens.ui.accent)
        } else {
            rgba((tokens.ui.accent << 8) | TABBAR_SCROLLBAR_HOVER_ALPHA)
        };
        let phase = if emphasized {
            MotionPhase::Enter
        } else {
            MotionPhase::Exit
        };
        let target = if emphasized { 1.0 } else { 0.0 };

        // The visible thumb stays subtle, while the transparent hit target remains easy to drag.
        div()
            .id("workspace-tabbar-thin-scrollbar")
            .absolute()
            .left(px(0.0))
            .right(px(trailing))
            .bottom_0()
            .h(px(TABBAR_SCROLLBAR_DRAG_HEIGHT))
            .cursor(if scrollbar_dragging {
                CursorStyle::ClosedHand
            } else {
                CursorStyle::OpenHand
            })
            .on_hover(cx.listener(|this, hovered: &bool, _window, cx| {
                if this.scrollbar_hovered != *hovered {
                    this.scrollbar_hovered = *hovered;
                    cx.notify();
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    let Some(g) = this.scrollbar_geometry() else {
                        return;
                    };
                    let x = f32::from(event.position.x);
                    let offset = x - g.viewport_left - g.thumb_left;
                    this.scrollbar_grab = Some(if (0.0..=g.thumb_width).contains(&offset) {
                        offset
                    } else {
                        g.thumb_width / 2.
                    });
                    this.scroll_thumb(x, g, window, cx);
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .absolute()
                    .left(px(geometry.thumb_left))
                    .bottom_0()
                    .w(px(geometry.thumb_width))
                    .h(px(TABBAR_SCROLLBAR_HEIGHT))
                    .rounded(px(TABBAR_SCROLLBAR_RADIUS))
                    .with_spring(
                        "workspace-tabbar-scrollbar-emphasis",
                        phase_spring(tokens, MotionDuration::Micro, phase, target),
                        move |thumb, progress| {
                            let mix = progress.clamp(0.0, 1.0);
                            thumb.bg(Rgba {
                                r: lerp(idle_color.r, active_color.r, mix),
                                g: lerp(idle_color.g, active_color.g, mix),
                                b: lerp(idle_color.b, active_color.b, mix),
                                a: lerp(idle_color.a, active_color.a, mix),
                            })
                        },
                    ),
            )
            .into_any_element()
    }

    pub fn begin_exit(&mut self, mut visual: ExitingTabVisual, cx: &mut Context<Self>) {
        let id = visual.tab_id;
        if self.state.pending_close_anchor_tab.take() == Some(id)
            && let Some(layout) = &self.painted_layout
        {
            let successor = layout
                .items
                .iter()
                .skip_while(|item| !(item.kind == TabStripItemKind::Live && item.tab_id == id))
                .skip(1)
                .find(|item| item.kind == TabStripItemKind::Live)
                .map(|item| item.tab_id);
            self.state.close_button_width_anchor = successor.map(|next_id| (next_id, visual.width));
        }
        let timer = cx.background_executor().timer(visual.duration);
        visual.started_at = cx.background_executor().now();
        self.state.exiting_tabs.push(visual);
        cx.spawn(async move |weak, cx| {
            timer.await;
            let _ = weak.update(cx, |strip, cx| {
                if let Some(i) = strip.state.exiting_tabs.iter().position(|e| e.tab_id == id) {
                    let slot = strip.state.exiting_tabs.remove(i).visual_index;
                    for exit in &mut strip.state.exiting_tabs {
                        if exit.visual_index > slot {
                            exit.visual_index -= 1
                        }
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }
}

fn icon(icon: LucideIcon, size: f32, color: Rgba) -> AnyElement {
    svg()
        .path(icon.path())
        .size(px(size))
        .text_color(color)
        .into_any_element()
}

impl Render for MeasuredTabStrip {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(frame) = (self.frame)(&self.state, window, cx) else {
            return div().into_any_element();
        };
        let layout = Rc::new(frame.layout);
        self.content_width = layout.content_width();
        self.painted_layout = Some(layout.clone());
        self.painted_active = None;
        self.state.advance_edge_scroll(&layout, window, cx);
        let tokens = frame.tokens;
        let theme = tokens.ui;
        let modern = tokens.is_modern_shell();
        let in_titlebar = modern && frame.placement == TabStripPlacement::Titlebar;
        let in_window_chrome = modern && frame.placement == TabStripPlacement::WindowChrome;
        let joins_canvas = in_titlebar || in_window_chrome;
        let sheet_radius = oxideterm_gpui_ui::surface::modern_workspace_sheet_radius(&tokens);
        let bar_background = if in_titlebar {
            rgba(0x00000000)
        } else if !modern || in_window_chrome {
            frame.background
        } else if frame.translucent {
            rgba((theme.bg_panel << 8) | if theme.is_light() { 0x72 } else { 0x5c })
        } else if theme.is_light() {
            rgb(crate::chrome::mix_rgb(theme.bg_panel, theme.bg_card, 0.25))
        } else {
            rgb(theme.bg_panel)
        };
        let bar = div()
            .when(in_titlebar, |bar| bar.w_full())
            .ml(px(frame.leading_margin))
            .h(px(tokens.metrics.tabbar_height))
            .flex()
            .flex_row()
            .items_center()
            .relative()
            .overflow_hidden()
            .bg(bar_background)
            // Keep a quiet hairline below sheet-mounted tabs, or the chrome seam
            // beneath classic / Zen / fallback chrome tabs; omit when merged into the titlebar.
            .when(!in_titlebar, |bar| {
                bar.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .h(px(1.0))
                        .bg(if modern && !in_window_chrome {
                            oxideterm_gpui_ui::hairline_divider_color(&tokens, frame.translucent)
                        } else {
                            frame.divider
                        }),
                )
            });
        // Tauri's scroll container measures the full inline-flex tab row as
        // scrollWidth. GPUI's ScrollHandle computes max_offset from direct
        // child bounds, so tab items must stay direct children of this viewport.
        // Keep overflow hidden instead of overflow_x_scroll: the custom wheel
        // adapter owns browser-style scrollLeft clamping, while track_scroll
        // still measures and applies the offset without GPUI boundary overscroll.
        let mut scroll_viewport = div()
            .id("workspace-tab-scroll-viewport")
            .debug_selector(|| "workspace-tab-scroll-viewport".into())
            .h_full()
            .flex_1()
            .min_w(px(0.0))
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .pl(px(if modern && !joins_canvas {
                tokens.metrics.tabbar_leading_offset.max(10.0)
            } else {
                tokens.metrics.tabbar_leading_offset
            }))
            .overflow_hidden()
            .track_scroll(&self.state.scroll_handle)
            .on_hover(cx.listener(|this, hovered: &bool, _window, cx| {
                if !*hovered
                    && (this.state.close_button_width_anchor.is_some()
                        || this.state.pending_close_anchor_tab.is_some())
                {
                    this.state.close_button_width_anchor = None;
                    this.state.pending_close_anchor_tab = None;
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(move |this, event: &ScrollEvent, window, cx| {
                let max = (this.content_width
                    - f32::from(this.state.scroll_handle.bounds().size.width))
                .max(0.);
                let width = this.state.scroll_handle.bounds().size.width;
                let d = event.delta.pixel_delta_for_viewport(
                    px(tokens.metrics.tabbar_height),
                    gpui::size(width, width),
                );
                let delta = tabbar_wheel_scroll_delta(f32::from(d.x), f32::from(d.y));
                let current = f32::from(-this.state.scroll_handle.offset().x);
                let next = if max <= 1. {
                    0.
                } else {
                    tabbar_scroll_x_after_wheel(current, delta, max)
                };
                if (current - next).abs() >= 0.01 {
                    this.scroll_to(next, max, window, cx);
                }
                if delta != 0. || max <= 1. {
                    cx.stop_propagation()
                }
            }));
        if !self.state.exiting_tabs.is_empty() {
            window.request_animation_frame();
        }
        let live_tab_count = layout
            .items
            .iter()
            .filter(|item| item.kind == TabStripItemKind::Live)
            .count();
        let insertion_slot = self.state.drag.as_ref().and_then(|drag| {
            (drag.mode == TabDragMode::Reorder
                && tab_reorder_target_visible_index(drag.from_index, drag.drop_target_index)
                    != drag.from_index)
                .then_some(drag.drop_target_index)
        });
        let mut visible_tab_index = 0;
        let next_is_active: Vec<bool> = layout
            .items
            .iter()
            .enumerate()
            .map(|(idx, _)| {
                layout.items[idx + 1..]
                    .iter()
                    .find(|next| next.kind == TabStripItemKind::Live)
                    .is_some_and(|next| frame.active == Some(next.tab_id))
            })
            .collect();

        for ((item_index, item), visual) in layout.items.iter().enumerate().zip(frame.visuals) {
            let tab_id = item.tab_id;
            let tab_width = item.width;
            if let TabStripItemKind::Exiting(index) = item.kind {
                let exiting = &self.state.exiting_tabs[index];
                let bg = if exiting.was_active {
                    if !modern || frame.translucent {
                        frame.active_background
                    } else if joins_canvas {
                        rgb(theme.bg)
                    } else if theme.is_light() {
                        rgb(theme.bg_card)
                    } else {
                        rgb(theme.bg_elevated)
                    }
                } else if modern {
                    rgba(0x00000000)
                } else {
                    frame.idle_background
                };
                scroll_viewport = scroll_viewport.child(exit_visual(
                    &tokens,
                    frame.divider,
                    bg,
                    visual.icon,
                    exiting,
                    item.width,
                    cx.background_executor().now(),
                ));
                continue;
            }
            let tab_text = visual.title;
            if item.kind == TabStripItemKind::Returning {
                scroll_viewport = scroll_viewport.child(return_placeholder(
                    &tokens,
                    tab_id,
                    visual.icon,
                    &tab_text,
                    tab_width,
                ));
                continue;
            }
            let active = frame.active == Some(tab_id);
            if active {
                let left_gutter = if modern && !(in_titlebar && item_index == 0) {
                    1.0
                } else {
                    0.0
                };
                let right_gutter = if modern { 1.0 } else { 0.0 };
                self.painted_active = Some((tab_id, left_gutter, right_gutter));
            }
            let has_bell_highlight = visual.bell;
            let show_reconnect_progress = visual.status.is_some();
            let current_visible_index = visible_tab_index;
            visible_tab_index += 1;
            let drag_state = self.state.drag.as_ref();
            let drag_active = drag_state.is_some_and(|drag| drag.active);
            let is_being_dragged = drag_state.is_some_and(|drag| drag.tab_id == tab_id);
            let after_last = insertion_slot == Some(live_tab_count)
                && current_visible_index + 1 == live_tab_count;

            let tab_text_color = TabVisual::color(&tokens, active, visual.bell, visual.unread);
            let select = self.dispatch.clone();
            let context = self.dispatch.clone();
            let close = self.dispatch.clone();
            let title_move = self.dispatch.clone();
            let title_leave = self.dispatch.clone();
            let close_button = self.dispatch.clone();
            let strip = cx.weak_entity();
            let select_strip = strip.clone();
            let drag_layout = layout.clone();
            let tooltip = visual.tooltip.unwrap_or_else(|| tab_text.clone());
            let detachable = frame.supports_detach && visual.detachable;
            let a11y_select = self.dispatch.clone();
            let tab_group = gpui::SharedString::from(format!("workspace-tab-group-{}", tab_id.0));
            let next_tab_active = next_is_active[item_index];
            let modern_tab_radius = if joins_canvas {
                tokens.radii.modern_row()
            } else {
                (sheet_radius - 4.0).max(8.0)
            };
            let modern_tab_bg = if frame.translucent {
                if joins_canvas {
                    if oxideterm_gpui_ui::in_app_frosted_glass_enabled() {
                        oxideterm_gpui_ui::surface::in_app_frosted_glass_canvas_background(&tokens)
                    } else {
                        frame.active_background
                    }
                } else {
                    let base = if theme.is_light() {
                        theme.bg_card
                    } else {
                        theme.bg_elevated
                    };
                    let alpha = ((oxideterm_gpui_ui::surface::glass_panel_opacity(&tokens) + 0.12)
                        .clamp(0.24, 0.92)
                        * 255.0)
                        .round() as u32;
                    oxideterm_gpui_ui::surface::color_with_alpha(base, alpha)
                }
            } else if joins_canvas {
                rgb(theme.bg)
            } else if theme.is_light() {
                rgb(theme.bg_card)
            } else {
                rgb(theme.bg_elevated)
            };
            let modern_tab_border = if show_reconnect_progress {
                rgb(theme.warning)
            } else if joins_canvas {
                crate::frame::modern_sheet_border_and_seam(&tokens, !frame.translucent).0
            } else {
                rgba((theme.border_strong << 8) | if theme.is_light() { 0x48 } else { 0x28 })
            };
            // Fill the full 34px strip height with top-rounded modern tabs that
            // connect seamlessly down into the workbench sheet below.
            let modern_active_backdrop = (modern && active).then(|| {
                let surface = div()
                    .absolute()
                    .inset_0()
                    .rounded_t(px(modern_tab_radius))
                    .border_t_1()
                    .border_l_1()
                    .border_r_1()
                    .border_color(modern_tab_border)
                    .bg(modern_tab_bg);
                if frame.translucent {
                    surface.into_any_element()
                } else {
                    oxideterm_gpui_ui::surface::opaque_control_surface(surface)
                }
            });
            let tab_element = oxideterm_gpui_ui::tab_a11y(
                div().id(("workspace-tab", tab_id.0)),
                tab_text.clone(),
                active,
                current_visible_index,
                live_tab_count,
            )
            .group(tab_group.clone())
            .on_a11y_action(gpui::AccessibleAction::Click, move |_, window, cx| {
                a11y_select(ShellTabRequest::Select(tab_id), window, cx);
            })
            .debug_selector(move || format!("workspace-tab-{}", tab_id.0))
            .w_full()
            .h_full()
            .when_else(
                modern,
                |tab| tab.pl(px(9.0)).pr(px(5.0)).gap(px(4.0)),
                |tab| {
                    tab.px(px(tokens.metrics.tab_padding_x))
                        .gap(px(tokens.metrics.tab_gap))
                },
            )
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .when(modern, |tab| {
                tab.rounded_t(px(modern_tab_radius))
                    .when(show_reconnect_progress && !active, |tab| {
                        tab.border_t_1()
                            .border_l_1()
                            .border_r_1()
                            .border_color(rgb(theme.warning))
                    })
                    .when_some(modern_active_backdrop, |tab, backdrop| tab.child(backdrop))
            })
            .when(!modern, |tab| {
                tab.when(active && current_visible_index > 0, |tab| {
                    tab.border_l_1().border_color(frame.divider)
                })
                .when(active || show_reconnect_progress, |tab| {
                    tab.border_r_1().border_color(if show_reconnect_progress {
                        rgb(theme.warning)
                    } else {
                        frame.divider
                    })
                })
                .when(
                    !active && !show_reconnect_progress && !next_tab_active,
                    |tab| {
                        tab.child(
                            div()
                                .absolute()
                                .right_0()
                                .top(px((tokens.metrics.tabbar_height - 14.0).max(4.0) / 2.0))
                                .h(px(14.0))
                                .w(px(1.0))
                                .bg(frame.divider),
                        )
                    },
                )
            })
            .bg(if modern {
                rgba(0x00000000)
            } else if active {
                frame.active_background
            } else {
                frame.idle_background
            })
            .when(!active, |tab| {
                let hover_bg = oxideterm_gpui_ui::control_soft_hover_color(&tokens);
                tab.hover(move |style| style.bg(hover_bg))
            })
            .text_color(tab_text_color)
            .opacity(if is_being_dragged && drag_active {
                0.5
            } else {
                1.0
            })
            .on_mouse_down(MouseButton::Left, move |event, window, cx| {
                let _ = select_strip.update(cx, |strip, cx| {
                    strip.state.pending_close_anchor_tab = None;
                    if visual.draggable && event.click_count == 1 {
                        cx.notify();
                        strip.state.start_drag(
                            tab_id,
                            current_visible_index,
                            frame.active.filter(|id| *id != tab_id),
                            event.position,
                            &drag_layout,
                            detachable,
                        )
                    }
                });
                select(ShellTabRequest::Select(tab_id), window, cx);
                cx.stop_propagation()
            })
            .on_mouse_down(MouseButton::Right, move |event, window, cx| {
                context(
                    ShellTabRequest::ContextMenu(tab_id, event.position),
                    window,
                    cx,
                );
                cx.stop_propagation()
            })
            .on_mouse_down(MouseButton::Middle, move |_, window, cx| {
                if visual.closeable {
                    close(
                        ShellTabRequest::CloseTab {
                            tab: tab_id,
                            select_first: false,
                        },
                        window,
                        cx,
                    )
                }
                cx.stop_propagation()
            })
            .on_mouse_move(move |event, window, cx| {
                title_move(
                    ShellTabRequest::ShowTitle(tab_id, tooltip.clone(), event.position),
                    window,
                    cx,
                )
            })
            .on_hover(move |hovered, window, cx| {
                if !hovered {
                    title_leave(ShellTabRequest::HideTitle(tab_id), window, cx)
                }
            })
            .when(
                show_reconnect_progress || (!modern && active) || visual.env_color.is_some(),
                |tab| {
                    let env_hex = visual.env_color.map(|color| color.rgb_hex(&tokens));
                    let bar_color = if show_reconnect_progress {
                        rgb(theme.warning)
                    } else if let Some(hex) = env_hex {
                        rgba((hex << 8) | if active { 0xff } else { 0x99 })
                    } else {
                        rgb(theme.accent)
                    };
                    let inset = if modern {
                        if env_hex.is_some() && !show_reconnect_progress {
                            8.0
                        } else {
                            tokens.radii.sm
                        }
                    } else {
                        0.0
                    };
                    tab.child(
                        div()
                            .absolute()
                            .top_0()
                            .left(px(inset))
                            .right(px(inset))
                            .h(px(tokens.metrics.tab_active_accent_height))
                            .when(modern, |bar| bar.rounded_full())
                            .bg(bar_color),
                    )
                },
            )
            .when_some(
                visual.progress.filter(|_| !show_reconnect_progress),
                |tab, (percent, color)| {
                    let inset = if modern { 8.0 } else { 2.0 };
                    let track_alpha = if theme.is_light() { 0x1e } else { 0x26 };
                    let track = div()
                        .absolute()
                        .bottom(px(if modern { 2.0 } else { 0.0 }))
                        .left(px(inset))
                        .right(px(inset))
                        .h(px(2.0))
                        .rounded_full()
                        .overflow_hidden()
                        .bg(rgba((color << 8) | track_alpha));
                    if let Some(p) = percent {
                        let ratio = f32::from(p.min(100)) / 100.0;
                        tab.child(
                            track.child(
                                div()
                                    .h_full()
                                    .w(gpui::relative(ratio))
                                    .rounded_full()
                                    .bg(rgb(color)),
                            ),
                        )
                    } else {
                        // Calm luminous centered energy bar for indeterminate OSC 7501
                        // / 9;4 tasks without spawning an idle animation clock.
                        tab.child(
                            track.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left(gpui::relative(0.22))
                                    .w(gpui::relative(0.56))
                                    .rounded_full()
                                    .bg(rgba((color << 8) | 0xd6)),
                            ),
                        )
                    }
                },
            )
            .when_some(visual.env_color, |tab, env_color| {
                let hex = env_color.rgb_hex(&tokens);
                tab.child(div().flex_none().size(px(6.0)).rounded_full().bg(rgb(hex)))
            })
            .child(
                div()
                    .relative()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(visual.icon),
            )
            .child(
                div()
                    .id(("workspace-tab-title", tab_id.0))
                    .debug_selector(move || format!("workspace-tab-title-{}", tab_id.0))
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .items_center()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(px(tokens.metrics.tab_font_size))
                    .line_height(px((tokens.metrics.tab_font_size + 2.0).round()))
                    .when(active, |title| {
                        title.font_weight(if modern {
                            gpui::FontWeight::SEMIBOLD
                        } else {
                            gpui::FontWeight::MEDIUM
                        })
                    })
                    .child(tab_text),
            )
            .when_some(
                visual.activity.filter(|_| !show_reconnect_progress),
                |tab, badge| {
                    let light = theme.is_light();
                    let bg_alpha = if badge.attention {
                        if light { 0x22 } else { 0x2e }
                    } else if light {
                        0x18
                    } else {
                        0x24
                    };
                    let border_alpha = if badge.attention {
                        if light { 0x52 } else { 0x66 }
                    } else if light {
                        0x36
                    } else {
                        0x46
                    };
                    let pill = div()
                        .flex_none()
                        .h(px(16.0))
                        .when_else(
                            badge.progress.is_some(),
                            |pill| pill.px(px(5.0)).gap(px(3.0)),
                            |pill| pill.w(px(18.0)),
                        )
                        .when_else(
                            modern,
                            |pill| pill.rounded_full(),
                            |pill| pill.rounded(px(tokens.radii.sm)),
                        )
                        .border_1()
                        .border_color(rgba((badge.color << 8) | border_alpha))
                        .bg(rgba((badge.color << 8) | bg_alpha))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(badge.icon, 10.5, rgb(badge.color)));
                    tab.child(match badge.progress {
                        Some(p) => pill.child(
                            div()
                                .text_size(px(10.0))
                                .line_height(px(12.0))
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .font_features(oxideterm_gpui_ui::tabular_nums_features())
                                .text_color(rgb(badge.color))
                                .child(format!("{p}%")),
                        ),
                        None => pill,
                    })
                },
            )
            .when(has_bell_highlight && !active, |tab| {
                tab.child(
                    div()
                        .size(px(6.0))
                        .rounded_full()
                        .bg(rgb(theme.warning))
                        .flex_shrink_0(),
                )
            })
            .children(visual.status)
            .when(visual.closeable && !show_reconnect_progress, |tab| {
                let close_hover_bg = oxideterm_gpui_ui::control_soft_hover_color(&tokens);
                tab.child(
                    div()
                        .size(px(tokens.metrics.tab_close_button_size))
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded(px(tokens.radii.sm))
                        .cursor_pointer()
                        .text_color(rgb(theme.text_muted))
                        .when(!active, |btn| {
                            btn.opacity(0.0)
                                .group_hover(tab_group.clone(), |style| style.opacity(1.0))
                        })
                        .hover(move |style| style.bg(close_hover_bg).text_color(rgb(theme.text)))
                        .child(icon(
                            LucideIcon::X,
                            tokens.metrics.tab_close_icon_size,
                            rgb(theme.text_muted),
                        ))
                        .on_mouse_down(MouseButton::Left, {
                            let strip = strip.clone();
                            move |_, window, cx| {
                                let _ = strip.update(cx, |strip, _| {
                                    strip.state.pending_close_anchor_tab = Some(tab_id);
                                });
                                close_button(
                                    ShellTabRequest::CloseTab {
                                        tab: tab_id,
                                        select_first: true,
                                    },
                                    window,
                                    cx,
                                );
                                cx.stop_propagation()
                            }
                        }),
                )
            });
            // Keep the measured slot dimensions explicit so animated wrappers
            // preserve exact tabbar height and dead-center vertical alignment.
            scroll_viewport = scroll_viewport.child(oxideterm_gpui_ui::motion::slide_fade_in_x(
                &tokens,
                ("workspace-tab-open", tab_id.0),
                div()
                    .w(px(tab_width))
                    .h(px(tokens.metrics.tabbar_height))
                    .flex_none()
                    .relative()
                    .flex()
                    .items_center()
                    .when(modern, |slot| slot.px(px(1.0)).pt(px(3.0)))
                    // Only adjacent tabs need a gutter. The first titlebar slot
                    // shares its leading edge with the workbench below.
                    .when(in_titlebar && item_index == 0, |slot| slot.pl(px(0.0)))
                    .when(
                        insertion_slot == Some(current_visible_index) || after_last,
                        |slot| {
                            slot.child(
                                div()
                                    .absolute()
                                    .when_else(
                                        after_last,
                                        |line| line.right_0(),
                                        |line| line.left_0(),
                                    )
                                    .top(px(if modern { 2.0 } else { 0.0 }))
                                    .bottom(px(if modern { 2.0 } else { 0.0 }))
                                    .w(px(2.0))
                                    .when(modern, |line| line.rounded_full())
                                    .bg(rgb(theme.accent)),
                            )
                        },
                    )
                    .child(tab_element),
                -12.0,
                oxideterm_gpui_ui::motion::MotionDuration::Control,
            ));
        }

        let trailing = frame.quick_actions_width;
        let bar = bar
            .child(self.pointer_capture(layout, tokens.metrics.tabbar_height, cx))
            .child(scroll_viewport.children(frame.filler))
            .child(self.scrollbar(&tokens, trailing, cx))
            .children(frame.quick_actions)
            .into_any_element();
        if frame.translucent && !joins_canvas {
            oxideterm_gpui_ui::surface::tab_surface(&tokens, bar)
        } else {
            bar
        }
    }
}

fn return_placeholder(
    tokens: &ThemeTokens,
    tab_id: TabId,
    tab_icon: AnyElement,
    tab_title: &str,
    tab_width: f32,
) -> AnyElement {
    let theme = tokens.ui;
    let accent = theme.accent;
    let modern = tokens.is_modern_shell();
    let placeholder = div()
        .w_full()
        .h_full()
        .when_else(
            modern,
            |tab| tab.pl(px(9.0)).pr(px(5.0)).gap(px(4.0)),
            |tab| {
                tab.px(px(tokens.metrics.tab_padding_x))
                    .gap(px(tokens.metrics.tab_gap))
            },
        )
        .flex()
        .items_center()
        .when_else(
            modern,
            |tab| {
                tab.rounded_t(px(8.0))
                    .border_t_1()
                    .border_l_1()
                    .border_r_1()
            },
            |tab| tab.rounded(px(tokens.radii.sm)).border_1(),
        )
        .border_color(rgba((accent << 8) | 0x88))
        .bg(rgba((accent << 8) | 0x18))
        .text_color(rgba((theme.text << 8) | 0xcc))
        .child(tab_icon)
        .child(
            div()
                .flex_1()
                .whitespace_nowrap()
                .text_size(px(tokens.metrics.tab_font_size))
                .child(tab_title.to_string()),
        )
        .child(icon(
            LucideIcon::PanelLeft,
            tokens.metrics.tab_close_icon_size,
            rgba((accent << 8) | 0xcc),
        ));

    // The placeholder participates in tab layout, so later tabs move out
    // of the future slot before the detached window is actually closed.
    div()
        .id(("detached-tab-return-placeholder", tab_id.0))
        .w(px(tab_width))
        .h_full()
        .flex_none()
        .when(modern, |slot| slot.px(px(1.0)).pt(px(3.0)))
        .flex()
        .items_center()
        .child(placeholder)
        .into_any_element()
}

fn exit_visual(
    tokens: &ThemeTokens,
    divider: Rgba,
    bg: Rgba,
    tab_icon: AnyElement,
    exiting: &ExitingTabVisual,
    width: f32,
    now: web_time::Instant,
) -> AnyElement {
    let theme = tokens.ui;
    let modern = tokens.is_modern_shell();
    let tab = div()
        .w(px(if modern {
            (exiting.width - 2.0).max(0.0)
        } else {
            exiting.width
        }))
        .h_full()
        .flex_none()
        .relative()
        .when_else(
            modern,
            |tab| tab.pl(px(9.0)).pr(px(5.0)).gap(px(4.0)),
            |tab| {
                tab.px(px(tokens.metrics.tab_padding_x))
                    .gap(px(tokens.metrics.tab_gap))
            },
        )
        .flex()
        .items_center()
        .when(modern, |tab| {
            tab.rounded_t(px(8.0)).when(exiting.was_active, |tab| {
                tab.border_t_1()
                    .border_l_1()
                    .border_r_1()
                    .border_color(oxideterm_gpui_ui::control_border_color(tokens))
            })
        })
        .when(!modern, |tab| tab.border_r_1().border_color(divider))
        .bg(bg)
        .text_color(rgb(if exiting.was_active {
            if modern {
                theme.text_heading
            } else {
                theme.text
            }
        } else {
            theme.text_muted
        }))
        .when(!modern && exiting.was_active, |tab| {
            tab.child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(tokens.metrics.tab_active_accent_height))
                    .bg(rgb(theme.accent)),
            )
        })
        .child(tab_icon)
        .child(
            div()
                .flex_1()
                .whitespace_nowrap()
                .text_size(px(tokens.metrics.tab_font_size))
                .child(exiting.title.clone()),
        )
        .child(icon(
            LucideIcon::X,
            tokens.metrics.tab_close_icon_size,
            rgb(theme.text_muted),
        ));
    let visibility = exiting.exit_visibility(now, tokens.motion.enabled);
    let content_opacity = (visibility * 1.45).clamp(0.0, 1.0);
    // The strip and the clipping viewport consume the same animated width, while
    // inner text/icons clear earlier so labels never crush against the edge.
    let tab_id = exiting.tab_id;
    div()
        .id(("workspace-tab-exit", exiting.tab_id.0))
        .debug_selector(move || format!("workspace-tab-exit-{}", tab_id.0))
        .h_full()
        .w(px(width))
        .flex_none()
        .flex()
        .items_center()
        .when(modern, |slot| slot.px(px(2.0)).pt(px(3.0)))
        .overflow_hidden()
        .opacity(visibility)
        .child(tab.opacity(content_opacity))
        .into_any_element()
}
