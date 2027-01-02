use std::{cell::Cell, panic::Location, rc::Rc};

use gpui::{
    AnyElement, App, AppContext, CursorStyle, Div, Element, ElementId, EmptyView,
    InteractiveElement, IntoElement, ParentElement, Point, RenderOnce, ScrollHandle, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, div, prelude::FluentBuilder, px,
};

const SCROLLBAR_LAYER_WIDTH: f32 = 10.0;
const SCROLLBAR_THUMB_WIDTH: f32 = 5.0;
const SCROLLBAR_THUMB_HOVER_WIDTH: f32 = 7.0;
const SCROLLBAR_THUMB_RADIUS: f32 = 3.0;
const SCROLLBAR_THUMB_HOVER_RADIUS: f32 = 3.5;
const SCROLLBAR_THUMB_RIGHT_INSET: f32 = 2.0;
const SCROLLBAR_MIN_THUMB_LENGTH: f32 = 32.0;
const SCROLLBAR_THUMB_ALPHA: f32 = 0.32;
const SCROLLBAR_THUMB_TRACK_HOVER_ALPHA: f32 = 0.56;
const SCROLLBAR_THUMB_HOVER_ALPHA: f32 = 0.72;
const SCROLLBAR_TRACK_HOVER_ALPHA: f32 = 0.06;

/// Navigation is opt-in: only the focused list or page may interpret these keys.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ScrollKey {
    Up,
    Down,
    PageUp,
    PageDown,
    Home,
    End,
}

impl ScrollKey {
    pub fn from_keystroke(key: &gpui::Keystroke) -> Option<Self> {
        let m = key.modifiers;
        if m.control || m.platform || m.alt || m.shift {
            return None;
        }
        Some(match key.key.as_str() {
            "up" | "arrowup" => Self::Up,
            "down" | "arrowdown" => Self::Down,
            "pageup" | "page_up" => Self::PageUp,
            "pagedown" | "page_down" => Self::PageDown,
            "home" => Self::Home,
            "end" => Self::End,
            _ => return None,
        })
    }

    pub fn scroll_handle(self, handle: &ScrollHandle, line: gpui::Pixels) -> bool {
        self.scroll(&ScrollbarHandle::Scroll(handle.clone()), line)
    }

    pub fn scroll_list(self, state: &gpui::ListState, line: gpui::Pixels) -> bool {
        if self == Self::End {
            // Variable-height items may not have been measured yet.
            state.scroll_to_end();
            return true;
        }
        self.scroll(&ScrollbarHandle::List(state.clone()), line)
    }

    fn scroll(self, handle: &ScrollbarHandle, line: gpui::Pixels) -> bool {
        let offset = handle.offset();
        let limit = handle.max_offset().y.max(px(0.));
        let page = gpui::ScrollDelta::page_step(handle.bounds().size.height, line);
        let y = match self {
            Self::Up => offset.y + line,
            Self::Down => offset.y - line,
            Self::PageUp => offset.y + page,
            Self::PageDown => offset.y - page,
            Self::Home => px(0.),
            Self::End => -limit,
        }
        .clamp(-limit, px(0.));
        if y == offset.y {
            return false;
        }
        handle.set_offset(Point::new(offset.x, y));
        true
    }

    /// Move by complete rows in the measured viewport. Page keys move the
    /// viewport even if the next selected row was already visible.
    pub fn navigate_rows(
        self,
        handle: &gpui::UniformListScrollHandle,
        spec: crate::virtual_list::TauriVirtualListSpec,
        current: Option<usize>,
        count: usize,
        wrap_arrows: bool,
    ) -> Option<usize> {
        use crate::virtual_list::{TauriVirtualScrollAlign, scroll_tauri_virtual_list_to_index};
        let last = count.checked_sub(1)?;
        let base = handle.0.borrow().base_handle.clone();
        let height = base.bounds().size.height;
        if spec.row_height <= px(0.) {
            return None;
        }
        let top = ((-base.offset().y / spec.row_height) as usize).min(last);
        let step = ((height / spec.row_height) as usize)
            .saturating_sub(1)
            .max(1);
        let next = match self {
            Self::Home => 0,
            Self::End => last,
            Self::Up => match current {
                None | Some(0) if wrap_arrows => last,
                _ => current.map_or(top, |i| i.saturating_sub(1)),
            },
            Self::Down => match current {
                Some(i) if i == last && wrap_arrows => 0,
                _ => current.map_or(if wrap_arrows { 0 } else { top }, |i| (i + 1).min(last)),
            },
            Self::PageUp | Self::PageDown => {
                let from = current
                    .filter(|i| (top..=top.saturating_add(step)).contains(i))
                    .unwrap_or(top);
                let advance = |i: usize| {
                    if self == Self::PageUp {
                        i.saturating_sub(step)
                    } else {
                        i.saturating_add(step).min(last)
                    }
                };
                let max = (spec.row_height * count as f32 - height).max(px(0.));
                base.set_offset(Point::new(
                    base.offset().x,
                    -(spec.row_height * advance(top) as f32).min(max),
                ));
                advance(from)
            }
        };
        scroll_tauri_virtual_list_to_index(handle, next, spec, TauriVirtualScrollAlign::Nearest);
        Some(next)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ScrollbarGeometry {
    viewport_length: f32,
    max_offset: f32,
    thumb_length: f32,
    thumb_start: f32,
}

#[derive(Clone)]
enum ScrollbarHandle {
    Scroll(ScrollHandle),
    List(gpui::ListState),
}

impl ScrollbarHandle {
    fn bounds(&self) -> gpui::Bounds<gpui::Pixels> {
        match self {
            Self::Scroll(handle) => handle.bounds(),
            Self::List(state) => state.viewport_bounds(),
        }
    }
    fn max_offset(&self) -> Point<gpui::Pixels> {
        match self {
            Self::Scroll(handle) => handle.max_offset(),
            Self::List(state) => state.max_offset_for_scrollbar(),
        }
    }
    fn offset(&self) -> Point<gpui::Pixels> {
        match self {
            Self::Scroll(handle) => handle.offset(),
            Self::List(state) => state.scroll_px_offset_for_scrollbar(),
        }
    }
    fn set_offset(&self, offset: Point<gpui::Pixels>) {
        match self {
            Self::Scroll(handle) => handle.set_offset(offset),
            Self::List(state) => state.set_offset_from_scrollbar(offset),
        }
    }
    fn begin_drag(&self) {
        if let Self::List(state) = self {
            state.scrollbar_drag_started();
        }
    }
    fn end_drag(&self) {
        if let Self::List(state) = self {
            state.scrollbar_drag_ended();
        }
    }
}

#[derive(Clone)]
struct ScrollbarDragState {
    on_scroll: Option<Rc<dyn Fn()>>,
    scroll_handle: ScrollbarHandle,
    axis: ScrollbarAxis,
    start_inset: f32,
    end_inset: f32,
    grab_offset: Rc<Cell<f32>>,
}

fn clamped_track_insets(viewport_length: f32, start_inset: f32, end_inset: f32) -> (f32, f32) {
    let start = start_inset.max(0.0);
    let end = end_inset.max(0.0);
    let total = start + end;
    if total <= 0.0 || viewport_length <= 0.0 {
        return (0.0, 0.0);
    }
    let max_total = (viewport_length - 16.0).max(0.0);
    if total <= max_total {
        (start, end)
    } else {
        let scale = max_total / total;
        (start * scale, end * scale)
    }
}

fn scroll_position_from_handle_offset(offset: f32, max_offset: f32) -> f32 {
    // GPUI stores scroll offsets as negative content translations.
    (-offset).clamp(0.0, max_offset)
}

fn scrollbar_geometry_for_track(
    viewport_length: f32,
    track_length: f32,
    max_offset: f32,
    scroll_position: f32,
) -> Option<ScrollbarGeometry> {
    if viewport_length <= 0.0 || track_length <= 0.0 || max_offset <= 0.0 {
        return None;
    }
    let content_length = viewport_length + max_offset;
    // Compact scroll surfaces can be shorter than the preferred thumb size.
    // Cap the minimum first so `clamp` always receives an ordered range.
    let minimum_thumb_length = SCROLLBAR_MIN_THUMB_LENGTH.min(track_length);
    let thumb_length =
        (viewport_length / content_length * track_length).clamp(minimum_thumb_length, track_length);
    let thumb_travel = (track_length - thumb_length).max(0.0);
    let thumb_start = scroll_position.clamp(0.0, max_offset) / max_offset * thumb_travel;
    Some(ScrollbarGeometry {
        viewport_length: track_length,
        max_offset,
        thumb_length,
        thumb_start,
    })
}

#[cfg_attr(not(test), allow(dead_code))]
fn scrollbar_geometry(
    viewport_length: f32,
    max_offset: f32,
    scroll_position: f32,
) -> Option<ScrollbarGeometry> {
    scrollbar_geometry_for_track(
        viewport_length,
        viewport_length,
        max_offset,
        scroll_position,
    )
}

fn scroll_position_for_thumb_start(thumb_start: f32, geometry: ScrollbarGeometry) -> f32 {
    let thumb_travel = (geometry.viewport_length - geometry.thumb_length).max(0.0);
    if thumb_travel <= 0.0 {
        return 0.0;
    }
    thumb_start.clamp(0.0, thumb_travel) / thumb_travel * geometry.max_offset
}

fn scroll_position_for_track_click(
    pointer_position: f32,
    track_start: f32,
    geometry: ScrollbarGeometry,
) -> Option<f32> {
    let relative_position = pointer_position - track_start;
    if relative_position >= geometry.thumb_start
        && relative_position <= geometry.thumb_start + geometry.thumb_length
    {
        // Click landed on the thumb itself: preserve drag initiation without jumping.
        return None;
    }
    let centered_thumb_start = relative_position - geometry.thumb_length * 0.5;
    Some(scroll_position_for_thumb_start(
        centered_thumb_start,
        geometry,
    ))
}

impl ScrollbarDragState {
    fn update(&self, pointer: Point<gpui::Pixels>, window: &mut Window) {
        let bounds = self.scroll_handle.bounds();
        let max_offset = self.scroll_handle.max_offset();
        let (viewport_length, maximum, pointer_position, track_start) = match self.axis {
            ScrollbarAxis::Vertical => (
                f32::from(bounds.size.height),
                f32::from(max_offset.y),
                f32::from(pointer.y),
                f32::from(bounds.top()),
            ),
            ScrollbarAxis::Horizontal => (
                f32::from(bounds.size.width),
                f32::from(max_offset.x),
                f32::from(pointer.x),
                f32::from(bounds.left()),
            ),
            ScrollbarAxis::Both => return,
        };
        let (start_inset, end_inset) =
            clamped_track_insets(viewport_length, self.start_inset, self.end_inset);
        let track_length = (viewport_length - start_inset - end_inset).max(0.0);
        let Some(geometry) =
            scrollbar_geometry_for_track(viewport_length, track_length, maximum, 0.0)
        else {
            return;
        };
        let thumb_start = pointer_position - (track_start + start_inset) - self.grab_offset.get();
        let scroll_position = scroll_position_for_thumb_start(thumb_start, geometry);
        let current = self.scroll_handle.offset();
        let next = match self.axis {
            ScrollbarAxis::Vertical => Point::new(current.x, px(-scroll_position)),
            ScrollbarAxis::Horizontal => Point::new(px(-scroll_position), current.y),
            ScrollbarAxis::Both => return,
        };
        if current != next {
            if let Some(on_scroll) = &self.on_scroll {
                on_scroll();
            }
            self.scroll_handle.set_offset(next);
            window.refresh();
        }
    }
}

pub trait ScrollableElement: InteractiveElement + Styled + ParentElement + Element + Sized {
    fn vertical_scrollbar(self, scroll_handle: &ScrollHandle) -> Self {
        self.child(
            Scrollbar::new(scroll_handle)
                .id("scrollbar_layer")
                .axis(ScrollbarAxis::Vertical),
        )
    }

    fn horizontal_scrollbar(self, scroll_handle: &ScrollHandle) -> Self {
        self.child(
            Scrollbar::new(scroll_handle)
                .id("scrollbar_layer")
                .axis(ScrollbarAxis::Horizontal),
        )
    }

    /// Stops scroll propagation only while this `overflow_y_scroll` container
    /// actually consumes vertical movement within its scrollable range.
    fn chain_vertical_scroll(self, scroll_handle: &ScrollHandle) -> Self
    where
        Self: StatefulInteractiveElement,
    {
        let scroll_handle = scroll_handle.clone();
        self.on_scroll(move |event, window, cx| {
            if matches!(event.delta, gpui::ScrollDelta::Pages(_)) {
                // Div already clamps page units and consumes them only on movement.
                return;
            }
            // Div's built-in scroll listener updates the offset first in bubble
            // phase without clamping; clamp immediately so boundary ticks do not
            // overshoot and only consume the event when movement stayed inside bounds.
            let raw_delta = event.delta.pixel_delta(window.line_height());
            let applied_delta_y = if raw_delta.y != px(0.0) {
                raw_delta.y
            } else {
                raw_delta.x
            };
            let after = scroll_handle.offset();
            let max_y = scroll_handle.max_offset().y.max(px(0.0));
            let clamped_after_y = after.y.clamp(-max_y, px(0.0));
            if clamped_after_y != after.y {
                scroll_handle.set_offset(Point::new(after.x, clamped_after_y));
            }
            let clamped_before_y = (after.y - applied_delta_y).clamp(-max_y, px(0.0));
            if clamped_after_y != clamped_before_y {
                cx.stop_propagation();
            }
        })
    }

    // Preserve the viewport's call site so sibling scroll areas own separate state.
    #[track_caller]
    fn overflow_y_scrollbar(self) -> Scrollable<Self> {
        Scrollable::new(self, ScrollbarAxis::Vertical)
    }

    #[track_caller]
    fn overflow_x_scrollbar(self) -> Scrollable<Self> {
        Scrollable::new(self, ScrollbarAxis::Horizontal)
    }

    #[track_caller]
    fn overflow_scrollbar(self) -> Scrollable<Self> {
        Scrollable::new(self, ScrollbarAxis::Both)
    }
}

impl ScrollableElement for Div {}

impl<E> ScrollableElement for Stateful<E>
where
    E: ParentElement + Styled + Element,
    Self: InteractiveElement,
{
}

#[derive(IntoElement)]
pub struct Scrollable<E: InteractiveElement + Styled + ParentElement + Element> {
    id: ElementId,
    element: E,
    axis: ScrollbarAxis,
    vertical_right_inset: f32,
    horizontal_end_inset: f32,
    external_scroll_handle: Option<ScrollHandle>,
    stop_scroll_propagation: bool,
}

impl<E> Scrollable<E>
where
    E: InteractiveElement + Styled + ParentElement + Element,
{
    #[track_caller]
    fn new(element: E, axis: ScrollbarAxis) -> Self {
        Self {
            id: ElementId::CodeLocation(*Location::caller()),
            element,
            axis,
            vertical_right_inset: 0.0,
            horizontal_end_inset: 0.0,
            external_scroll_handle: None,
            stop_scroll_propagation: false,
        }
    }

    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    pub fn track_scroll(mut self, handle: &ScrollHandle) -> Self {
        self.external_scroll_handle = Some(handle.clone());
        self
    }

    pub fn stop_scroll_propagation(mut self) -> Self {
        self.stop_scroll_propagation = true;
        self
    }

    /// Offsets the vertical scrollbar inward from the right edge so it stays
    /// outside an overlaid right-edge resize hotzone.
    pub fn vertical_scrollbar_right_inset(mut self, inset: f32) -> Self {
        self.vertical_right_inset = inset.max(0.0);
        self
    }

    /// Insets the left and right ends of a horizontal scrollbar so its track
    /// stays on the straight bottom segment of a rounded parent shell.
    pub fn horizontal_scrollbar_inset(mut self, inset: f32) -> Self {
        self.horizontal_end_inset = inset.max(0.0);
        self
    }
}

impl<E> Styled for Scrollable<E>
where
    E: InteractiveElement + Styled + ParentElement + Element,
{
    fn style(&mut self) -> &mut StyleRefinement {
        self.element.style()
    }
}

impl<E> ParentElement for Scrollable<E>
where
    E: InteractiveElement + Styled + ParentElement + Element,
{
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.element.extend(elements);
    }
}

impl InteractiveElement for Scrollable<Div> {
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.element.interactivity()
    }
}

impl InteractiveElement for Scrollable<Stateful<Div>> {
    fn interactivity(&mut self) -> &mut gpui::Interactivity {
        self.element.interactivity()
    }
}

impl<E> RenderOnce for Scrollable<E>
where
    E: InteractiveElement + Styled + ParentElement + Element + 'static,
{
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        // Hoist both style and interactivity (`.occlude()`, `.on_mouse_down()`,
        // `.on_scroll()` from `overlay_content_boundary`, etc.) onto the outer
        // wrapper so inner scroll-area wheel handling is never occluded or
        // preempted by a child's bubble listener.
        let mut outer_interactivity = std::mem::take(self.element.interactivity());
        let scroll_handle = match self.external_scroll_handle {
            Some(handle) => handle,
            None => window
                .use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::new())
                .read(cx)
                .clone(),
        };
        let mut style = std::mem::take(&mut outer_interactivity.base_style);
        let restrict_scroll_to_axis = style.restrict_scroll_to_axis == Some(true);
        let auto_height_popup = self.axis == ScrollbarAxis::Vertical
            && style.size.height.is_none()
            && style.max_size.height.is_some();

        let mut root = div();
        outer_interactivity.element_id = Some(self.id);
        *root.interactivity() = outer_interactivity;
        if !auto_height_popup {
            root = root.size_full();
        }
        let popup_max_h = if auto_height_popup {
            // Keep inner padding and child flex layout on the scrolling content so
            // short popups size naturally while the scrollbar stays pinned to the frame.
            self.element.style().padding = std::mem::take(&mut style.padding);
            self.element.style().gap = std::mem::take(&mut style.gap);
            self.element.style().display = style.display;
            self.element.style().flex_direction = style.flex_direction;
            self.element.style().flex_wrap = style.flex_wrap;
            self.element.style().align_items = style.align_items;
            self.element.style().justify_content = style.justify_content;
            style.max_size.height
        } else {
            None
        };
        let rem_size = window.rem_size();
        let corner_px = |radius: Option<gpui::AbsoluteLength>| {
            radius.map_or(0.0, |len| f32::from(len.to_pixels(rem_size)).max(0.0))
        };
        let vertical_top_inset = corner_px(style.corner_radii.top_right);
        let vertical_bottom_inset = corner_px(style.corner_radii.bottom_right);
        let horizontal_left_inset =
            corner_px(style.corner_radii.bottom_left).max(self.horizontal_end_inset);
        let horizontal_right_inset =
            corner_px(style.corner_radii.bottom_right).max(self.horizontal_end_inset);
        *root.style() = style;
        root.style()
            .position
            .get_or_insert(gpui::Position::Relative);
        if self.axis != ScrollbarAxis::Horizontal {
            root.style().display.get_or_insert(gpui::Display::Flex);
            root.style()
                .flex_direction
                .get_or_insert(gpui::FlexDirection::Column);
        }

        let mut area = div()
            .id("scroll-area")
            .flex()
            .when(auto_height_popup, |area| area.w_full().min_h_0().min_w_0())
            .when(!auto_height_popup, |area| {
                area.size_full()
                    .when(self.axis != ScrollbarAxis::Horizontal, |area| {
                        area.flex_1().min_h_0().min_w_0()
                    })
            })
            .map(|this| match self.axis {
                ScrollbarAxis::Vertical => this.flex_col().overflow_y_scroll(),
                ScrollbarAxis::Horizontal => this.flex_row().overflow_x_scroll(),
                ScrollbarAxis::Both => this.flex_col().items_start().overflow_scroll(),
            })
            .track_scroll(&scroll_handle)
            .when(restrict_scroll_to_axis, |area| {
                area.restrict_scroll_to_axis()
            })
            .when(self.stop_scroll_propagation, |area| {
                area.on_scroll(|_, _, cx| cx.stop_propagation())
            })
            .child(if auto_height_popup {
                self.element.flex_none().w_full()
            } else {
                match self.axis {
                    // Preserve intrinsic width and height for two-axis scrolling so wide
                    // nowrap lines overflow horizontally instead of being clamped to the viewport.
                    ScrollbarAxis::Both => self.element.flex_none().min_w_full(),
                    ScrollbarAxis::Vertical | ScrollbarAxis::Horizontal => self.element.flex_1(),
                }
            });
        if let Some(max_h) = popup_max_h {
            area.style().max_size.height = Some(max_h);
        }

        root.child(area).child(
            Scrollbar::new(&scroll_handle)
                .id("scrollbar")
                .axis(self.axis)
                .right_inset(self.vertical_right_inset)
                .vertical_end_insets(vertical_top_inset, vertical_bottom_inset)
                .horizontal_end_insets(horizontal_left_inset, horizontal_right_inset),
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScrollbarAxis {
    Vertical,
    Horizontal,
    Both,
}

#[derive(IntoElement)]
pub struct Scrollbar {
    on_scroll: Option<Rc<dyn Fn()>>,
    id: ElementId,
    scroll_handle: ScrollbarHandle,
    axis: ScrollbarAxis,
    right_inset: f32,
    vertical_top_inset: f32,
    vertical_bottom_inset: f32,
    horizontal_left_inset: f32,
    horizontal_right_inset: f32,
}

impl Scrollbar {
    pub fn new(scroll_handle: &ScrollHandle) -> Self {
        Self {
            on_scroll: None,
            id: "scrollbar".into(),
            scroll_handle: ScrollbarHandle::Scroll(scroll_handle.clone()),
            axis: ScrollbarAxis::Vertical,
            right_inset: 0.0,
            vertical_top_inset: 0.0,
            vertical_bottom_inset: 0.0,
            horizontal_left_inset: 0.0,
            horizontal_right_inset: 0.0,
        }
    }

    pub fn for_list(state: &gpui::ListState) -> Self {
        Self {
            on_scroll: None,
            id: "list-scrollbar".into(),
            scroll_handle: ScrollbarHandle::List(state.clone()),
            axis: ScrollbarAxis::Vertical,
            right_inset: 0.0,
            vertical_top_inset: 0.0,
            vertical_bottom_inset: 0.0,
            horizontal_left_inset: 0.0,
            horizontal_right_inset: 0.0,
        }
    }

    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    pub fn axis(mut self, axis: ScrollbarAxis) -> Self {
        self.axis = axis;
        self
    }

    /// Offsets a vertical scrollbar away from the container's right edge so it
    /// does not fall beneath an overlaid right-edge resize hotzone.
    pub fn right_inset(mut self, inset: f32) -> Self {
        self.right_inset = inset.max(0.0);
        self
    }

    pub fn vertical_end_insets(mut self, top: f32, bottom: f32) -> Self {
        self.vertical_top_inset = top.max(0.0);
        self.vertical_bottom_inset = bottom.max(0.0);
        self
    }

    pub fn horizontal_end_insets(mut self, left: f32, right: f32) -> Self {
        self.horizontal_left_inset = left.max(0.0);
        self.horizontal_right_inset = right.max(0.0);
        self
    }

    pub fn on_vertical_scroll(mut self, callback: impl Fn() + 'static) -> Self {
        self.on_scroll = Some(Rc::new(callback));
        self
    }
}

impl RenderOnce for Scrollbar {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        match self.axis {
            ScrollbarAxis::Vertical => render_vertical_scrollbar(
                self.id,
                &self.scroll_handle,
                self.right_inset,
                self.vertical_top_inset,
                self.vertical_bottom_inset,
                self.on_scroll,
                window,
            ),
            ScrollbarAxis::Horizontal => render_horizontal_scrollbar(
                self.id,
                &self.scroll_handle,
                self.horizontal_left_inset,
                self.horizontal_right_inset,
                window,
            ),
            ScrollbarAxis::Both => div()
                .id(self.id)
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .child(render_vertical_scrollbar(
                    "vertical-scrollbar",
                    &self.scroll_handle,
                    self.right_inset,
                    self.vertical_top_inset,
                    self.vertical_bottom_inset,
                    self.on_scroll,
                    window,
                ))
                .child(render_horizontal_scrollbar(
                    "horizontal-scrollbar",
                    &self.scroll_handle,
                    self.horizontal_left_inset,
                    self.horizontal_right_inset,
                    window,
                ))
                .into_any_element(),
        }
    }
}

fn render_vertical_scrollbar(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollbarHandle,
    right_inset: f32,
    top_inset: f32,
    bottom_inset: f32,
    on_scroll: Option<Rc<dyn Fn()>>,
    window: &mut Window,
) -> AnyElement {
    let bounds = scroll_handle.bounds();
    let viewport_height = f32::from(bounds.size.height);
    let max_offset_y = f32::from(scroll_handle.max_offset().y);
    let scroll_position =
        scroll_position_from_handle_offset(f32::from(scroll_handle.offset().y), max_offset_y);
    let (clamped_top, clamped_bottom) =
        clamped_track_insets(viewport_height, top_inset, bottom_inset);
    let track_height = (viewport_height - clamped_top - clamped_bottom).max(0.0);
    let Some(geometry) =
        scrollbar_geometry_for_track(viewport_height, track_height, max_offset_y, scroll_position)
    else {
        return div().id(id).into_any_element();
    };
    let base_color = window.text_style().color;
    let thumb_color = base_color.alpha(SCROLLBAR_THUMB_ALPHA);
    let thumb_track_hover_color = base_color.alpha(SCROLLBAR_THUMB_TRACK_HOVER_ALPHA);
    let thumb_hover_color = base_color.alpha(SCROLLBAR_THUMB_HOVER_ALPHA);
    let track_hover_color = base_color.alpha(SCROLLBAR_TRACK_HOVER_ALPHA);
    let drag_state = ScrollbarDragState {
        on_scroll: on_scroll.clone(),
        scroll_handle: scroll_handle.clone(),
        axis: ScrollbarAxis::Vertical,
        start_inset: top_inset,
        end_inset: bottom_inset,
        grab_offset: Rc::new(Cell::new(0.0)),
    };

    let track_handle = scroll_handle.clone();
    let track_on_scroll = on_scroll;
    let release = scroll_handle.clone();
    let release_outside = scroll_handle.clone();
    div()
        .id(id)
        .group("vertical-scrollbar-track")
        .absolute()
        .top(px(clamped_top))
        .right(px(right_inset))
        .bottom(px(clamped_bottom))
        .w(px(SCROLLBAR_LAYER_WIDTH))
        .cursor_pointer()
        .hover(move |track| track.bg(track_hover_color))
        .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
            let bounds = track_handle.bounds();
            let viewport_height = f32::from(bounds.size.height);
            let max_offset = f32::from(track_handle.max_offset().y);
            let current = track_handle.offset();
            let scroll_position =
                scroll_position_from_handle_offset(f32::from(current.y), max_offset);
            let (start, end) = clamped_track_insets(viewport_height, top_inset, bottom_inset);
            let track_height = (viewport_height - start - end).max(0.0);
            let Some(current_geometry) = scrollbar_geometry_for_track(
                viewport_height,
                track_height,
                max_offset,
                scroll_position,
            ) else {
                return;
            };
            let Some(target) = scroll_position_for_track_click(
                f32::from(event.position.y),
                f32::from(bounds.top()) + start,
                current_geometry,
            ) else {
                return;
            };
            let next = Point::new(current.x, px(-target));
            if current != next {
                if let Some(callback) = &track_on_scroll {
                    callback();
                }
                track_handle.set_offset(next);
                window.refresh();
            }
            cx.stop_propagation();
        })
        .child(
            div()
                .id("vertical-scrollbar-thumb")
                .absolute()
                .right(px(SCROLLBAR_THUMB_RIGHT_INSET))
                .top(px(geometry.thumb_start))
                .w(px(SCROLLBAR_THUMB_WIDTH))
                .h(px(geometry.thumb_length))
                .rounded(px(SCROLLBAR_THUMB_RADIUS))
                .bg(thumb_color)
                .group_hover("vertical-scrollbar-track", move |thumb| {
                    thumb
                        .w(px(SCROLLBAR_THUMB_HOVER_WIDTH))
                        .rounded(px(SCROLLBAR_THUMB_HOVER_RADIUS))
                        .bg(thumb_track_hover_color)
                })
                .hover(move |thumb| thumb.bg(thumb_hover_color))
                .cursor(CursorStyle::OpenHand)
                .on_mouse_up(gpui::MouseButton::Left, move |_, _, _| release.end_drag())
                .on_mouse_up_out(gpui::MouseButton::Left, move |_, _, _| {
                    release_outside.end_drag()
                })
                .on_drag(drag_state, |drag, position, _window, cx| {
                    drag.scroll_handle.begin_drag();
                    drag.grab_offset.set(f32::from(position.y));
                    cx.new(|_| EmptyView)
                })
                .on_drag_move::<ScrollbarDragState>(|event, window, cx| {
                    event.drag(cx).update(event.event.position, window);
                    cx.stop_propagation();
                }),
        )
        .into_any_element()
}

fn render_horizontal_scrollbar(
    id: impl Into<ElementId>,
    scroll_handle: &ScrollbarHandle,
    left_inset: f32,
    right_inset: f32,
    window: &mut Window,
) -> AnyElement {
    let bounds = scroll_handle.bounds();
    let viewport_width = f32::from(bounds.size.width);
    let max_offset_x = f32::from(scroll_handle.max_offset().x);
    let scroll_position =
        scroll_position_from_handle_offset(f32::from(scroll_handle.offset().x), max_offset_x);
    let (clamped_left, clamped_right) =
        clamped_track_insets(viewport_width, left_inset, right_inset);
    let track_width = (viewport_width - clamped_left - clamped_right).max(0.0);
    let Some(geometry) =
        scrollbar_geometry_for_track(viewport_width, track_width, max_offset_x, scroll_position)
    else {
        return div().id(id).into_any_element();
    };
    let base_color = window.text_style().color;
    let thumb_color = base_color.alpha(SCROLLBAR_THUMB_ALPHA);
    let thumb_track_hover_color = base_color.alpha(SCROLLBAR_THUMB_TRACK_HOVER_ALPHA);
    let thumb_hover_color = base_color.alpha(SCROLLBAR_THUMB_HOVER_ALPHA);
    let track_hover_color = base_color.alpha(SCROLLBAR_TRACK_HOVER_ALPHA);
    let drag_state = ScrollbarDragState {
        on_scroll: None,
        scroll_handle: scroll_handle.clone(),
        axis: ScrollbarAxis::Horizontal,
        start_inset: left_inset,
        end_inset: right_inset,
        grab_offset: Rc::new(Cell::new(0.0)),
    };

    let track_handle = scroll_handle.clone();
    div()
        .id(id)
        .group("horizontal-scrollbar-track")
        .absolute()
        .left(px(clamped_left))
        .right(px(clamped_right))
        .bottom_0()
        .h(px(SCROLLBAR_LAYER_WIDTH))
        .cursor_pointer()
        .hover(move |track| track.bg(track_hover_color))
        .on_mouse_down(gpui::MouseButton::Left, move |event, window, cx| {
            let bounds = track_handle.bounds();
            let viewport_width = f32::from(bounds.size.width);
            let max_offset = f32::from(track_handle.max_offset().x);
            let current = track_handle.offset();
            let scroll_position =
                scroll_position_from_handle_offset(f32::from(current.x), max_offset);
            let (start, end) = clamped_track_insets(viewport_width, left_inset, right_inset);
            let track_width = (viewport_width - start - end).max(0.0);
            let Some(current_geometry) = scrollbar_geometry_for_track(
                viewport_width,
                track_width,
                max_offset,
                scroll_position,
            ) else {
                return;
            };
            let Some(target) = scroll_position_for_track_click(
                f32::from(event.position.x),
                f32::from(bounds.left()) + start,
                current_geometry,
            ) else {
                return;
            };
            let next = Point::new(px(-target), current.y);
            if current != next {
                track_handle.set_offset(next);
                window.refresh();
            }
            cx.stop_propagation();
        })
        .child(
            div()
                .id("horizontal-scrollbar-thumb")
                .absolute()
                .left(px(geometry.thumb_start))
                .bottom(px(SCROLLBAR_THUMB_RIGHT_INSET))
                .w(px(geometry.thumb_length))
                .h(px(SCROLLBAR_THUMB_WIDTH))
                .rounded(px(SCROLLBAR_THUMB_RADIUS))
                .bg(thumb_color)
                .group_hover("horizontal-scrollbar-track", move |thumb| {
                    thumb
                        .h(px(SCROLLBAR_THUMB_HOVER_WIDTH))
                        .rounded(px(SCROLLBAR_THUMB_HOVER_RADIUS))
                        .bg(thumb_track_hover_color)
                })
                .hover(move |thumb| thumb.bg(thumb_hover_color))
                .cursor(CursorStyle::OpenHand)
                .on_drag(drag_state, |drag, position, _window, cx| {
                    drag.grab_offset.set(f32::from(position.x));
                    cx.new(|_| EmptyView)
                })
                .on_drag_move::<ScrollbarDragState>(|event, window, cx| {
                    event.drag(cx).update(event.event.position, window);
                    cx.stop_propagation();
                }),
        )
        .into_any_element()
}

pub fn vertical_scrollbar_layer(id: impl Into<ElementId>, handle: &ScrollHandle) -> AnyElement {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .child(Scrollbar::new(handle).id(id))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Context, Modifiers, MouseButton, Render, TestAppContext, point, size};

    struct AdjacentScrollAreas;

    impl Render for AdjacentScrollAreas {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(
                    div().w(px(200.0)).h(px(40.0)).overflow_x_scrollbar().child(
                        div()
                            .w(px(80.0))
                            .h(px(30.0))
                            .flex_none()
                            .debug_selector(|| "short-content".into()),
                    ),
                )
                .child(
                    div().w(px(200.0)).h(px(40.0)).overflow_x_scrollbar().child(
                        div()
                            .w(px(600.0))
                            .h(px(30.0))
                            .flex_none()
                            .debug_selector(|| "long-content".into()),
                    ),
                )
        }
    }

    #[gpui::test]
    fn adjacent_scroll_areas_keep_independent_offsets_when_dragging(cx: &mut TestAppContext) {
        let (_, cx) = cx.add_window_view(|_, _| AdjacentScrollAreas);
        cx.simulate_resize(size(px(240.0), px(120.0)));
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        let short_before = cx.debug_bounds("short-content").unwrap();
        let long_before = cx.debug_bounds("long-content").unwrap();

        cx.simulate_mouse_down(
            point(px(20.0), px(75.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_move(
            point(px(60.0), px(75.0)),
            Some(MouseButton::Left),
            Modifiers::default(),
        );
        cx.simulate_mouse_move(
            point(px(120.0), px(75.0)),
            Some(MouseButton::Left),
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            point(px(120.0), px(75.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.update(|window, cx| window.draw(cx).clear(cx));

        assert_eq!(cx.debug_bounds("short-content").unwrap(), short_before);
        assert!(
            cx.debug_bounds("long-content").unwrap().left() < long_before.left() - px(100.0),
            "dragging the lower scrollbar must move its content"
        );
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("long-content").unwrap().left() < long_before.left() - px(100.0));
    }

    #[test]
    fn scrollbar_coordinates_translate_gpui_offsets_and_thumb_edges() {
        assert_eq!(scroll_position_from_handle_offset(-125.0, 300.0), 125.0);
        assert_eq!(scroll_position_from_handle_offset(20.0, 300.0), 0.0);
        let geometry = scrollbar_geometry(200.0, 600.0, 300.0).expect("scrollbar geometry");
        let thumb_travel = geometry.viewport_length - geometry.thumb_length;

        assert_eq!(scroll_position_for_thumb_start(0.0, geometry), 0.0);
        assert_eq!(
            scroll_position_for_thumb_start(thumb_travel, geometry),
            geometry.max_offset
        );
    }

    #[test]
    fn scrollbar_thumb_fits_viewports_shorter_than_preferred_minimum() {
        let geometry = scrollbar_geometry(24.0, 24.0, 0.0).expect("short scrollbar geometry");

        assert_eq!(geometry.thumb_length, 24.0);
        assert_eq!(geometry.thumb_start, 0.0);
        assert_eq!(scroll_position_for_thumb_start(0.0, geometry), 0.0);
    }

    struct NestedChainedScrollList {
        outer: gpui::ListState,
        inner: ScrollHandle,
        inner_content_height: gpui::Pixels,
    }

    impl Render for NestedChainedScrollList {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let inner = self.inner.clone();
            let inner_content_height = self.inner_content_height;
            div().size_full().child(
                gpui::list(self.outer.clone(), move |ix, _, _| {
                    if ix == 0 {
                        div()
                            .id("nested-scroll")
                            .w_full()
                            .max_h(px(60.0))
                            .overflow_y_scroll()
                            .track_scroll(&inner)
                            .chain_vertical_scroll(&inner)
                            .debug_selector(|| "nested-scroll-viewport".into())
                            .child(div().w_full().h(inner_content_height).flex_none())
                            .into_any_element()
                    } else {
                        div().w_full().h(px(220.0)).into_any_element()
                    }
                })
                .size_full(),
            )
        }
    }

    #[gpui::test]
    fn chain_vertical_scroll_forwards_unconsumed_wheel_events_to_outer_list(
        cx: &mut TestAppContext,
    ) {
        let outer = gpui::ListState::new(2, gpui::ListAlignment::Top, px(0.0)).measure_all();
        let inner = ScrollHandle::new();
        let (view, cx) = cx.add_window_view(|_, _| NestedChainedScrollList {
            outer: outer.clone(),
            inner: inner.clone(),
            inner_content_height: px(40.0),
        });
        cx.simulate_resize(size(px(240.0), px(160.0)));
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let nested_center = cx.debug_bounds("nested-scroll-viewport").unwrap().center();

        let scroll_at = |cx: &mut gpui::VisualTestContext, position, dy| {
            cx.simulate_event(gpui::ScrollEvent {
                position,
                delta: gpui::ScrollDelta::Pixels(point(px(0.0), dy)),
                modifiers: Modifiers::default(),
                touch_phase: gpui::TouchPhase::Moved,
                source: gpui::ScrollSource::Pointer,
            });
        };

        // Non-overflowing inner containers must not swallow outer list scrolling.
        scroll_at(cx, nested_center, px(-30.0));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            outer.scroll_px_offset_for_scrollbar().y < px(0.0),
            "non-overflowing nested scroll box must bubble wheel input to the outer list"
        );

        // Reset to overflowing inner content and scroll from top through bottom edge.
        view.update(cx, |this, cx| {
            this.outer.reset(2);
            this.inner.set_offset(point(px(0.0), px(0.0)));
            this.inner_content_height = px(120.0);
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let nested_center = cx.debug_bounds("nested-scroll-viewport").unwrap().center();
        assert_eq!(outer.scroll_px_offset_for_scrollbar().y, px(0.0));

        // Mid-range scroll moves only the inner container.
        scroll_at(cx, nested_center, px(-40.0));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(inner.offset().y, px(-40.0));
        assert_eq!(outer.scroll_px_offset_for_scrollbar().y, px(0.0));

        // Final tick into the bottom edge clamps without leaking to the outer list.
        scroll_at(cx, nested_center, px(-40.0));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(inner.offset().y, px(-60.0));
        assert_eq!(outer.scroll_px_offset_for_scrollbar().y, px(0.0));

        // Once already at the bottom limit, further down-scroll chains to the outer list.
        scroll_at(cx, nested_center, px(-30.0));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let outer_after_chain = outer.scroll_px_offset_for_scrollbar().y;
        assert!(
            outer_after_chain < px(0.0),
            "at inner bottom limit, further down-scroll must move the outer list"
        );

        // Scrolling back up while hovered over the nested box reclaims wheel input for inner.
        let nested_center = cx.debug_bounds("nested-scroll-viewport").unwrap().center();
        scroll_at(cx, nested_center, px(25.0));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(inner.offset().y, px(-35.0));
        assert_eq!(outer.scroll_px_offset_for_scrollbar().y, outer_after_chain);

        // A page can reach the edge, but only the following detent may
        // scroll the outer list. Its 160px viewport has seven 20px steps.
        view.update(cx, |this, cx| {
            // Leave more than one page of outer content beyond the viewport.
            this.outer.reset(3);
            this.inner_content_height = px(460.);
            this.inner.set_offset(point(px(0.), px(-399.)));
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let center = cx.debug_bounds("nested-scroll-viewport").unwrap().center();
        for expected in [0., -140.] {
            cx.simulate_event(gpui::ScrollEvent {
                position: center,
                delta: gpui::ScrollDelta::Pages(point(0., -1.)),
                modifiers: Modifiers::default(),
                touch_phase: gpui::TouchPhase::Moved,
                source: gpui::ScrollSource::Pointer,
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
            assert_eq!(inner.offset().y, px(-400.));
            assert_eq!(outer.scroll_px_offset_for_scrollbar().y, px(expected));
        }
    }

    struct BidirectionalLogModal;

    impl Render for BidirectionalLogModal {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .w(px(220.0))
                .max_h(px(160.0))
                .flex()
                .flex_col()
                .child(div().flex_none().h(px(30.0)))
                .child(
                    div()
                        .id("bidirectional-log-scroll")
                        .flex_1()
                        .min_h_0()
                        .max_h(px(120.0))
                        .overflow_scrollbar()
                        .child(
                            div()
                                .w(px(500.0))
                                .h(px(400.0))
                                .flex_none()
                                .debug_selector(|| "bidirectional-log-content".into()),
                        ),
                )
        }
    }

    #[gpui::test]
    fn overflow_scrollbar_scrolls_vertically_on_vertical_wheel_and_horizontally_on_horizontal_wheel(
        cx: &mut TestAppContext,
    ) {
        let (_, cx) = cx.add_window_view(|_, _| BidirectionalLogModal);
        cx.simulate_resize(size(px(260.0), px(200.0)));
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        let before = cx.debug_bounds("bidirectional-log-content").unwrap();
        let wheel_pos = point(px(100.0), px(80.0));

        // Vertical wheel must move content vertically without remapping to horizontal scroll.
        cx.simulate_event(gpui::ScrollEvent {
            position: wheel_pos,
            delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-45.0))),
            modifiers: Modifiers::default(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let after_vertical = cx.debug_bounds("bidirectional-log-content").unwrap();
        assert!(
            after_vertical.top() < before.top() - px(30.0),
            "vertical wheel must scroll bidirectional container vertically"
        );
        assert_eq!(
            after_vertical.left(),
            before.left(),
            "vertical wheel must not move bidirectional container horizontally"
        );

        // Horizontal wheel scrolls horizontally without disturbing vertical offset.
        cx.simulate_event(gpui::ScrollEvent {
            position: wheel_pos,
            delta: gpui::ScrollDelta::Pixels(point(px(-50.0), px(0.0))),
            modifiers: Modifiers::default(),
            touch_phase: gpui::TouchPhase::Moved,
            source: gpui::ScrollSource::Pointer,
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let after_horizontal = cx.debug_bounds("bidirectional-log-content").unwrap();
        assert!(
            after_horizontal.left() < before.left() - px(30.0),
            "horizontal wheel must scroll bidirectional container horizontally"
        );
        assert_eq!(after_horizontal.top(), after_vertical.top());
    }

    struct LeftSidebarWithHotzone {
        scroll: ScrollHandle,
        right_inset: f32,
        resize_hits: Rc<Cell<usize>>,
    }

    impl Render for LeftSidebarWithHotzone {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let resize_hits = self.resize_hits.clone();
            div()
                .relative()
                .w(px(240.0))
                .h(px(200.0))
                .child(
                    div()
                        .id("left-sidebar-scroll-body")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .child(div().w_full().h(px(800.0))),
                )
                .child(
                    Scrollbar::new(&self.scroll)
                        .id("left-sidebar-vertical-scrollbar")
                        .right_inset(self.right_inset),
                )
                .child(
                    crate::separator::sidebar_resize_hotzone_chrome(
                        "left-sidebar-hotzone-test",
                        gpui::rgb(0x445566),
                        true,
                    )
                    .right_0()
                    .top_0()
                    .bottom_0()
                    .on_mouse_down(
                        gpui::MouseButton::Left,
                        move |_, window, cx| {
                            resize_hits.set(resize_hits.get() + 1);
                            window.prevent_default();
                            cx.stop_propagation();
                        },
                    ),
                )
        }
    }

    #[gpui::test]
    fn vertical_scrollbar_right_inset_clears_overlaid_left_sidebar_resize_hotzone(
        cx: &mut TestAppContext,
    ) {
        let scroll = ScrollHandle::new();
        let resize_hits = Rc::new(Cell::new(0));
        let (view, cx) = cx.add_window_view(|_, _| LeftSidebarWithHotzone {
            scroll: scroll.clone(),
            right_inset: crate::separator::SIDEBAR_RESIZE_HOTZONE_WIDTH,
            resize_hits: resize_hits.clone(),
        });
        cx.simulate_resize(size(px(240.0), px(200.0)));
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }

        // With a 9px right-edge resize hotzone on a 240px left panel, the thumb
        // sits inside [224, 229] while the resize hotzone owns [231, 240].
        let thumb = point(px(226.0), px(18.0));
        let drag_end = point(thumb.x, px(120.0));
        cx.simulate_mouse_down(thumb, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(
            thumb + point(px(0.0), px(12.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_move(drag_end, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(drag_end, MouseButton::Left, Modifiers::default());
        assert_eq!(
            resize_hits.get(),
            0,
            "dragging the inset vertical scrollbar must not hit the sidebar resize hotzone"
        );
        assert!(
            scroll.offset().y < px(-100.0),
            "dragging the inset vertical scrollbar must scroll the panel"
        );

        let scrolled_offset = scroll.offset().y;
        let hotzone = point(px(236.0), px(40.0));
        cx.simulate_mouse_down(hotzone, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(hotzone, MouseButton::Left, Modifiers::default());
        assert_eq!(
            resize_hits.get(),
            1,
            "the right-edge resize hotzone must remain interactive beside the inset scrollbar"
        );
        assert_eq!(scroll.offset().y, scrolled_offset);

        // Regression contrast: without the inset, the default thumb at x=235 is
        // occluded by the 9px hotzone and hits resize instead of scrolling.
        scroll.set_offset(point(px(0.0), px(0.0)));
        view.update(cx, |view, cx| {
            view.right_inset = 0.0;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let default_thumb = point(px(235.0), px(18.0));
        cx.simulate_mouse_down(default_thumb, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(
            point(default_thumb.x, px(120.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            point(default_thumb.x, px(120.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        assert_eq!(resize_hits.get(), 2);
        assert_eq!(scroll.offset().y, px(0.0));
    }

    #[gpui::test]
    fn vertical_scrollbar_track_click_jumps_without_interfering_with_thumb(
        cx: &mut TestAppContext,
    ) {
        let scroll = ScrollHandle::new();
        let resize_hits = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view(|_, _| LeftSidebarWithHotzone {
            scroll: scroll.clone(),
            right_inset: crate::separator::SIDEBAR_RESIZE_HOTZONE_WIDTH,
            resize_hits: resize_hits.clone(),
        });
        cx.simulate_resize(size(px(240.0), px(200.0)));
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }

        // Thumb starts at y in [0, 50]; clicking directly on the thumb must not jump.
        cx.simulate_mouse_down(
            point(px(226.0), px(18.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            point(px(226.0), px(18.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        assert_eq!(scroll.offset().y, px(0.0));

        // Clicking lower on the track (y = 170) centers the thumb around 170 and scrolls down.
        cx.simulate_mouse_down(
            point(px(226.0), px(170.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            point(px(226.0), px(170.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            scroll.offset().y < px(-500.0),
            "clicking near bottom of track must jump downward, got {:?}",
            scroll.offset().y
        );
        assert_eq!(resize_hits.get(), 0);

        // Clicking back near the top of the track (y = 15) jumps back to the top.
        cx.simulate_mouse_down(
            point(px(226.0), px(15.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            point(px(226.0), px(15.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(scroll.offset().y, px(0.0));
    }

    struct MaxHeightPopupHarness {
        scroll: ScrollHandle,
        item_count: usize,
        parent_wheel_hits: Rc<Cell<usize>>,
    }

    impl Render for MaxHeightPopupHarness {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let mut popup = div()
                .w(px(180.0))
                .max_h(px(120.0))
                .p(px(4.0))
                .debug_selector(|| "max-height-popup-inner".into())
                .overflow_y_scrollbar()
                .id("max-height-popup")
                .track_scroll(&self.scroll)
                .stop_scroll_propagation();
            for index in 0..self.item_count {
                popup = popup.child(div().h(px(24.0)).w_full().child(format!("Item {index}")));
            }
            let parent_wheel_hits = self.parent_wheel_hits.clone();
            div()
                .size_full()
                .flex()
                .items_start()
                .on_scroll(move |_, _, _| {
                    parent_wheel_hits.set(parent_wheel_hits.get() + 1);
                })
                .child(crate::modal::overlay_content_boundary(popup))
        }
    }

    #[gpui::test]
    fn max_height_popup_scrollable_fits_short_content_and_caps_tall_content(
        cx: &mut TestAppContext,
    ) {
        let scroll = ScrollHandle::new();
        let parent_wheel_hits = Rc::new(Cell::new(0));
        let (view, cx) = cx.add_window_view(|_, _| MaxHeightPopupHarness {
            scroll: scroll.clone(),
            item_count: 2,
            parent_wheel_hits: parent_wheel_hits.clone(),
        });
        cx.simulate_resize(size(px(240.0), px(240.0)));
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        // Two 24px rows + 8px vertical padding must keep natural height (56px) without overflow.
        let short_bounds = scroll.bounds();
        assert_eq!(short_bounds.size.height, px(56.0));
        assert_eq!(scroll.max_offset().y, px(0.0));

        // Expanding to 20 rows must cap viewport height at max_h (120px) and scroll via mouse wheel
        // even when wrapped in `overlay_content_boundary`, without leaking wheel events to parent.
        view.update(cx, |this, cx| {
            this.item_count = 20;
            cx.notify();
        });
        for _ in 0..2 {
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        assert_eq!(scroll.bounds().size.height, px(120.0));
        assert!(scroll.max_offset().y > px(300.0));

        cx.simulate_event(gpui::ScrollEvent {
            position: point(px(60.0), px(60.0)),
            delta: gpui::ScrollDelta::Pixels(point(px(0.0), px(-72.0))),
            ..Default::default()
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            scroll.offset().y < px(-40.0),
            "mouse wheel over an overlay-bounded dropdown must scroll its list, got {:?}",
            scroll.offset().y
        );
        assert_eq!(
            parent_wheel_hits.get(),
            0,
            "dropdown wheel events must not leak to the underlying container"
        );

        cx.simulate_mouse_down(
            point(px(176.0), px(105.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.simulate_mouse_up(
            point(px(176.0), px(105.0)),
            MouseButton::Left,
            Modifiers::default(),
        );
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(
            scroll.offset().y < px(-200.0),
            "clicking the max-height popup scrollbar track must scroll its list"
        );
    }
}
