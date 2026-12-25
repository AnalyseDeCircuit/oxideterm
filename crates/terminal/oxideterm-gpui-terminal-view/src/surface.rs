use crate::{TerminalCanvasHost, TerminalMetrics, TerminalUiTheme};
use gpui::{prelude::*, *};

pub enum TerminalPointer<'a> {
    Down(&'a MouseDownEvent),
    Move(&'a MouseMoveEvent),
    Leave,
    Up(&'a MouseUpEvent),
    UpOutside(&'a MouseUpEvent),
    Scroll(&'a ScrollEvent),
}

pub trait TerminalSurfaceHost: TerminalCanvasHost + Focusable {
    fn pointer_event(
        &mut self,
        event: TerminalPointer<'_>,
        window: &mut Window,
        cx: &mut Context<Self>,
    );
    fn terminal_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool;
    fn terminal_key_up(&mut self, event: &KeyUpEvent, window: &mut Window, cx: &mut Context<Self>);
}

pub struct TerminalSurface<'a> {
    pub theme: &'a TerminalUiTheme,
    pub metrics: &'a TerminalMetrics,
    pub font_family: SharedString,
    pub background: Rgba,
    pub post_process: Option<TerminalPostProcessFilter>,
    pub scrollbar_drag: bool,
    pub scrollbar_hovered: bool,
    pub mouse_cursor: Option<&'static str>,
}

impl TerminalSurface<'_> {
    pub fn render<H: TerminalSurfaceHost>(
        self,
        focus: &FocusHandle,
        cx: &mut Context<H>,
        platform: impl FnOnce(Stateful<Div>, &mut Context<H>) -> Stateful<Div>,
    ) -> Stateful<Div> {
        let mut pane = div()
            .id("terminal-pane")
            .size_full()
            .relative()
            .when_some(self.post_process, |pane, filter| {
                pane.terminal_post_process(filter)
            })
            .cursor(if self.scrollbar_drag {
                CursorStyle::ClosedHand
            } else if self.scrollbar_hovered {
                CursorStyle::OpenHand
            } else if let Some(name) = self.mouse_cursor {
                match name {
                    "text" => CursorStyle::IBeam,
                    "vertical-text" => CursorStyle::IBeamCursorForVerticalLayout,
                    "pointer" => CursorStyle::PointingHand,
                    "crosshair" => CursorStyle::Crosshair,
                    "grab" => CursorStyle::OpenHand,
                    "grabbing" => CursorStyle::ClosedHand,
                    "alias" => CursorStyle::DragLink,
                    "copy" => CursorStyle::DragCopy,
                    "context-menu" => CursorStyle::ContextualMenu,
                    "no-drop" | "not-allowed" => CursorStyle::OperationNotAllowed,
                    "w-resize" => CursorStyle::ResizeLeft,
                    "e-resize" => CursorStyle::ResizeRight,
                    "n-resize" => CursorStyle::ResizeUp,
                    "s-resize" => CursorStyle::ResizeDown,
                    "ew-resize" => CursorStyle::ResizeLeftRight,
                    "ns-resize" => CursorStyle::ResizeUpDown,
                    "nesw-resize" => CursorStyle::ResizeUpRightDownLeft,
                    "nwse-resize" => CursorStyle::ResizeUpLeftDownRight,
                    "col-resize" => CursorStyle::ResizeColumn,
                    "row-resize" => CursorStyle::ResizeRow,
                    "none" => CursorStyle::None,
                    _ => CursorStyle::Arrow,
                }
            } else {
                CursorStyle::IBeam
            })
            .bg(self.background)
            .text_color(rgb(self.theme.foreground))
            .font_family(self.font_family)
            .text_size(self.metrics.font_size)
            .line_height(self.metrics.line_height)
            .key_context("TerminalInput")
            .track_focus(focus);
        for button in [MouseButton::Left, MouseButton::Right] {
            pane = pane.on_mouse_up_out(
                button,
                cx.listener(|host, event, w, cx| {
                    host.pointer_event(TerminalPointer::UpOutside(event), w, cx);
                }),
            );
        }
        pane = platform(pane, cx);
        let buttons = [MouseButton::Left, MouseButton::Middle, MouseButton::Right];
        for button in buttons {
            pane = pane.on_mouse_down(
                button,
                cx.listener(|host, event, w, cx| {
                    w.focus(&host.focus_handle(cx), cx);
                    host.pointer_event(TerminalPointer::Down(event), w, cx);
                }),
            );
        }
        pane = pane
            .on_mouse_move(cx.listener(|host, event, w, cx| {
                host.pointer_event(TerminalPointer::Move(event), w, cx);
            }))
            .on_hover(cx.listener(|host, hovered: &bool, w, cx| {
                if !hovered {
                    host.pointer_event(TerminalPointer::Leave, w, cx);
                }
            }));
        for button in buttons {
            pane = pane.on_mouse_up(
                button,
                cx.listener(|host, event, w, cx| {
                    host.pointer_event(TerminalPointer::Up(event), w, cx);
                }),
            );
        }
        pane.on_key_down(cx.listener(|host, event, window, cx| {
            // Printable text and browser paste must reach the platform input handler.
            if host.terminal_key_down(event, window, cx) {
                window.prevent_default();
                cx.stop_propagation();
            }
        }))
        .on_key_up(cx.listener(H::terminal_key_up))
        .on_scroll(cx.listener(|host, event, w, cx| {
            host.pointer_event(TerminalPointer::Scroll(event), w, cx);
        }))
    }

    pub fn content(element: impl IntoElement, top: f32, x: f32, y: f32) -> Div {
        // The element's inset bounds are shared by painting, hit testing and PTY sizing.
        div()
            .absolute()
            .top(px(top + y))
            .left(px(x))
            .right(px(x))
            .bottom(px(y))
            .overflow_hidden()
            .child(element)
    }
}

pub fn post_process(
    optical_bloom: bool,
    crt_effect: bool,
    crt_collapse: f32,
) -> Option<gpui::TerminalPostProcessFilter> {
    (optical_bloom || crt_effect || crt_collapse > 0.0).then(|| {
        gpui::TerminalPostProcessFilter {
            bloom: if optical_bloom {
                0.42
            } else if crt_effect {
                // Subtle phosphor bloom pairs naturally with CRT scanlines without blurring text.
                0.22
            } else {
                0.0
            },
            bloom_radius: px(if optical_bloom { 9.0 } else { 6.5 }),
            crt_curvature: if crt_effect { 0.026 } else { 0.0 },
            crt_scanlines: if crt_effect { 1.0 } else { 0.0 },
            crt_collapse,
        }
    })
}
