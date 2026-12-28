use std::time::Duration;

use crate::surface::{TerminalPointer, TerminalSurface, TerminalSurfaceHost};
use gpui::{
    App, Bounds, Context, Entity, FocusHandle, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Render, Styled, Window, div, rgba,
};
use oxideterm_terminal_emulator::{TermMode, TerminalSize};

use super::{TerminalView, TerminalViewEvent, ime::TerminalViewInputHandler};
use crate::{
    TerminalCanvasHost, TerminalElement, TerminalElementInput, TerminalMetrics,
    input::should_blink_cursor_for_mode, metrics::TERMINAL_CONTENT_PADDING,
};

pub(super) fn grid_size(
    cols: usize,
    rows: usize,
    metrics: &TerminalMetrics,
    scale: f32,
) -> TerminalSize {
    TerminalSize {
        cols,
        rows,
        cell_width: (metrics.cell_width_f32() * scale).ceil().max(1.0) as u16,
        cell_height: (metrics.line_height_f32() * scale).ceil().max(1.0) as u16,
    }
}

fn cells_in_span(span: Pixels, cell: f32) -> usize {
    // Pixel-aligned windows can be a fraction of a float ULP short of a whole cell.
    let cells = (f32::from(span) - 2.0 * TERMINAL_CONTENT_PADDING) / cell;
    let whole = if (cells - cells.round()).abs() <= 0.0001 {
        cells.round()
    } else {
        cells.floor()
    };
    (whole as usize).clamp(2, u16::MAX.into())
}

impl TerminalCanvasHost for TerminalView {
    fn viewport_changed(&mut self, bounds: Bounds<Pixels>, scale: f32, cx: &mut Context<Self>) {
        if self.viewport != Some((bounds, scale)) {
            self.viewport = Some((bounds, scale));
            self.pointer.hovered = None;
            self.resize_viewport(bounds, scale, cx);
            // An origin-only change still has to reach the next element's input geometry.
            cx.notify();
        }
    }

    fn register_input(
        view: Entity<Self>,
        focus: &FocusHandle,
        content: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.handle_input(focus, TerminalViewInputHandler::new(content, view), cx);
    }
}

impl TerminalView {
    pub(super) fn resize_viewport(
        &mut self,
        bounds: Bounds<Pixels>,
        scale: f32,
        cx: &mut Context<Self>,
    ) {
        self.resize_grid(
            grid_size(
                cells_in_span(bounds.size.width, self.metrics.cell_width_f32()),
                cells_in_span(bounds.size.height, self.metrics.line_height_f32()),
                &self.metrics,
                scale,
            ),
            cx,
        );
    }

    pub(super) fn resize_grid(&mut self, size: TerminalSize, cx: &mut Context<Self>) {
        let old = self.size;
        let scale = self.viewport.map_or(1., |(_, scale)| scale);
        let area = Some((
            (self.metrics.cell_width_f32() * scale * size.cols as f32).ceil() as u32,
            (self.metrics.line_height_f32() * scale * size.rows as f32).ceil() as u32,
        ));
        if (old.cols, old.rows, old.cell_width, old.cell_height)
            == (size.cols, size.rows, size.cell_width, size.cell_height)
            && self.pixel_area == area
        {
            return;
        }
        self.size = size;
        self.pixel_area = area;
        let events = self.emulator.get_mut().resize_with_area(size, area);
        self.route_events(events, cx);
        self.publish_snapshot(true, cx);
        self.refresh_search(cx);
        cx.emit(TerminalViewEvent::Resized(size));
    }

    fn observe_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.focus_subscriptions.is_none() {
            self.focus_subscriptions = Some([
                cx.on_focus(&self.focus, window, Self::sync_focus),
                cx.on_blur(&self.focus, window, Self::sync_focus),
                cx.observe_window_activation(window, Self::sync_focus),
                cx.observe_window_visibility(window, |view, _, window, cx| {
                    view.sync_focus(window, cx);
                }),
            ]);
            self.sync_focus(window, cx);
        }
    }

    fn sync_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused =
            self.focus.is_focused(window) && window.is_window_active() && window.is_visible();
        if !window.is_visible() {
            self.layout.borrow_mut().clear();
            self.cursor_layer = None;
        }
        if self.focused == focused {
            return;
        }
        self.focused = focused;
        if !focused {
            self.composition = Default::default();
            self.pointer = Default::default();
            self.menu = None;
            self.reported_keys.clear();
        }
        if self.mode().contains(TermMode::FOCUS_IN_OUT) {
            let bytes = if focused { b"\x1b[I" } else { b"\x1b[O" };
            cx.emit(TerminalViewEvent::SendBytes(bytes.to_vec()));
        }
        self.reset_blink(cx);
        cx.notify();
    }

    pub(super) fn reset_blink(&mut self, cx: &mut Context<Self>) {
        self.blink_task = None;
        self.cursor_visible = true;
        if let Some(layer) = &self.cursor_layer {
            layer.set_visible(true, cx);
        }
        self.update_blink(cx);
    }

    pub(super) fn update_blink(&mut self, cx: &mut Context<Self>) {
        let blink = self.composition.text.is_empty()
            && self.snapshot.cursor_row < self.snapshot.rows
            && self.snapshot.cursor_col < self.snapshot.cols
            && self.options.cursor
                != Some(oxideterm_terminal_emulator::TerminalCursorShape::Hidden)
            && should_blink_cursor_for_mode(
                self.options.blink,
                self.focused,
                self.emulator.borrow().cursor_blinking(),
                self.mode().contains(TermMode::ALT_SCREEN),
                self.snapshot.cursor_shape,
            );
        if !blink {
            self.blink_task = None;
            self.cursor_visible = true;
            self.cursor_layer = None;
        } else if self.blink_task.is_none() {
            // Holding the task (and only a weak view in its future) cancels it on blur or drop.
            self.blink_task = Some(cx.spawn(async |view, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(500))
                        .await;
                    if view
                        .update(cx, |view, cx| {
                            view.cursor_visible = !view.cursor_visible;
                            if let Some(layer) = &view.cursor_layer {
                                layer.set_visible(view.cursor_visible, cx);
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            }));
        }
    }
}

impl TerminalSurfaceHost for TerminalView {
    fn reports_physical_modifiers(&self) -> bool {
        self.mode()
            .intersects(TermMode::REPORT_ALL_KEYS_AS_ESC | TermMode::WIN32_INPUT)
    }
    fn pointer_event(
        &mut self,
        event: TerminalPointer<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TerminalPointer::Down(event) => self.mouse_down(event, window, cx),
            TerminalPointer::Up(event) | TerminalPointer::UpOutside(event) => {
                self.mouse_up(event, window, cx)
            }
            TerminalPointer::Move(event) => self.mouse_move(event, window, cx),
            TerminalPointer::Leave => {
                if self.pointer.hovered.take().is_some() {
                    cx.notify();
                }
            }
            TerminalPointer::Scroll(event) => self.scroll(event, window, cx),
        }
    }

    fn terminal_key_down(
        &mut self,
        event: &gpui::KeyDownEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.key_down(event, cx)
    }

    fn terminal_key_up(
        &mut self,
        event: &gpui::KeyUpEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.key_up(event, window, cx);
    }
}

impl Render for TerminalView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.observe_focus(window, cx);
        let mut snapshot = self.snapshot.as_ref().clone();
        if snapshot.cursor_shape != oxideterm_terminal_emulator::TerminalCursorShape::Hidden
            && let Some(shape) = self.options.cursor
        {
            snapshot.cursor_shape = shape;
        }
        let cursor_layer = self.blink_task.as_ref().map(|_| {
            self.cursor_layer
                .get_or_insert_with(|| gpui::PaintVisibility::new(window, self.cursor_visible))
                .clone()
        });
        let element = TerminalElement::new_with_images_and_bidi(
            snapshot,
            Vec::new(),
            self.selection.filter(|s| !s.is_empty()),
            self.metrics.clone(),
            self.theme.clone(),
            self.cursor_visible,
            None,
            None,
            self.search
                .as_ref()
                .map(|s| s.matches.clone())
                .unwrap_or_default(),
            self.search.as_ref().and_then(|s| s.selected),
            self.pointer.hovered.clone(),
            self.options.bidi,
            Some(TerminalElementInput {
                view: cx.entity(),
                focus_handle: self.focus.clone(),
                last_viewport_bounds: self.viewport.map(|(bounds, _)| bounds),
                last_viewport_scale_factor_bits: self.viewport.map(|(_, scale)| scale.to_bits()),
            }),
        )
        .cursor_layer(cursor_layer)
        .transparent_background(self.background_alpha.is_some())
        .highlight_rules(self.highlights.rules.clone())
        .selection_highlight_query(self.selection_highlight())
        .precomputed_search_matches()
        .preedit(self.composition.marked_text())
        .marked_text_caret(Some(self.composition.selection.end))
        .detect_file_paths_as_links(false)
        .layout_cache(self.layout.clone());

        let element = if let Some(scheme) = &self.highlights.scheme
            && !self.mode().contains(TermMode::ALT_SCREEN)
        {
            element.semantic_configuration(
                true,
                scheme.clone(),
                oxideterm_terminal_semantic::SemanticShellDialect::Auto,
            )
        } else {
            element
        };
        let root = TerminalSurface {
            mouse_cursor: self.snapshot.mouse_cursor,
            theme: &self.theme,
            metrics: &self.metrics,
            font_family: self.metrics.font.family.clone(),
            background: rgba(
                (self.theme.background << 8) | u32::from(self.background_alpha.unwrap_or(255)),
            ),
            post_process: crate::surface::post_process(
                self.highlights.bloom,
                self.highlights.crt,
                0.,
            ),
            scrollbar_drag: false,
            scrollbar_hovered: false,
        }
        .render(&self.focus, cx, |pane, cx| {
            pane.overflow_hidden()
                .on_mouse_up_out(MouseButton::Middle, cx.listener(Self::mouse_up))
        });
        let insets = self
            .sheet_corners
            .resolve(self.options.inset_x, self.options.inset_y, false);
        let content = TerminalSurface::content_with_insets(element, 0.0, insets);
        div()
            .relative()
            .size_full()
            .child(root.child(content))
            .children(self.search_panel(cx))
            .children(self.render_menu(window, cx))
    }
}
