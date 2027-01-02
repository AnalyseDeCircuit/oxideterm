use crate::{TerminalCanvasHost, TerminalUiTheme};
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
    fn reports_physical_modifiers(&self) -> bool;
}

pub struct TerminalSurface<'a> {
    pub theme: &'a TerminalUiTheme,
    pub background: Rgba,
    pub post_process: Option<TerminalPostProcessFilter>,
    pub scrollbar_drag: bool,
    pub scrollbar_hovered: bool,
    pub mouse_cursor: Option<&'static str>,
}

/// Per-edge logical pixel insets for the terminal grid.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TerminalEdgeInsets {
    pub top: f32,
    pub bottom: f32,
    pub left: f32,
    pub right: f32,
}

/// Outer sheet edges where a terminal pane sits directly against a bare rounded
/// workbench corner (no split header, tab strip, rail, or bottom dock buffering it).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TerminalSheetCorners {
    pub clearance: f32,
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

impl TerminalSheetCorners {
    /// Resolves effective per-edge padding while skipping top corner clearance
    /// whenever an internal top bar (`tmux -cc`, Serial, BLE) already buffers
    /// the terminal grid from the rounded top corners.
    pub fn resolve(
        self,
        padding_horizontal: f32,
        padding_vertical: f32,
        has_internal_top_bar: bool,
    ) -> TerminalEdgeInsets {
        let top_exposed = self.top && !has_internal_top_bar;
        let touches_any_corner =
            self.clearance > 0.0 && (top_exposed || self.bottom) && (self.left || self.right);
        if !touches_any_corner {
            return TerminalEdgeInsets {
                top: padding_vertical,
                bottom: padding_vertical,
                left: padding_horizontal,
                right: padding_horizontal,
            };
        }
        TerminalEdgeInsets {
            top: if top_exposed {
                padding_vertical.max(self.clearance)
            } else {
                padding_vertical
            },
            bottom: if self.bottom {
                padding_vertical.max(self.clearance)
            } else {
                padding_vertical
            },
            left: if self.left {
                padding_horizontal.max(self.clearance)
            } else {
                padding_horizontal
            },
            right: if self.right {
                padding_horizontal.max(self.clearance)
            } else {
                padding_horizontal
            },
        }
    }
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
            // Do not override font family or line metrics on the outer pane:
            // TerminalElement paints cells directly from TerminalMetrics, while
            // pane-mounted overlays and context menus must inherit the UI font.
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
        .on_physical_modifier(
            cx.listener(|host, event: &PhysicalModifierEvent, window, cx| {
                if !host.reports_physical_modifiers() {
                    return;
                }
                let keystroke = Keystroke {
                    key: event.key.into(),
                    modifiers: event.modifiers,
                    key_char: None,
                };
                if event.pressed {
                    host.terminal_key_down(
                        &KeyDownEvent {
                            keystroke,
                            is_held: false,
                            prefer_character_input: false,
                        },
                        window,
                        cx,
                    );
                } else {
                    host.terminal_key_up(&KeyUpEvent { keystroke }, window, cx);
                }
            }),
        )
        .on_scroll(cx.listener(|host, event, w, cx| {
            host.pointer_event(TerminalPointer::Scroll(event), w, cx);
        }))
    }

    pub fn content(element: impl IntoElement, top: f32, x: f32, y: f32) -> Div {
        Self::content_with_insets(
            element,
            top,
            TerminalEdgeInsets {
                top: y,
                bottom: y,
                left: x,
                right: x,
            },
        )
    }

    pub fn content_with_insets(
        element: impl IntoElement,
        top_chrome: f32,
        insets: TerminalEdgeInsets,
    ) -> Div {
        // The element's inset bounds are shared by painting, hit testing and PTY sizing.
        div()
            .absolute()
            .top(px(top_chrome + insets.top))
            .left(px(insets.left))
            .right(px(insets.right))
            .bottom(px(insets.bottom))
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

#[cfg(test)]
mod tests {
    use super::{TerminalEdgeInsets, TerminalSheetCorners};

    #[test]
    fn sheet_corner_clearance_yields_to_internal_top_bar_and_user_padding() {
        let top_left_corner = TerminalSheetCorners {
            clearance: 6.0,
            top: true,
            bottom: false,
            left: true,
            right: false,
        };
        assert_eq!(
            top_left_corner.resolve(1.0, 1.0, false),
            TerminalEdgeInsets {
                top: 6.0,
                bottom: 1.0,
                left: 6.0,
                right: 1.0,
            }
        );
        // Once tmux -cc / Serial / BLE mounts its top bar and the command bar
        // already buffers the bottom, no rounded corner remains exposed.
        assert_eq!(
            top_left_corner.resolve(1.0, 1.0, true),
            TerminalEdgeInsets {
                top: 1.0,
                bottom: 1.0,
                left: 1.0,
                right: 1.0,
            }
        );
        // Without a bottom command bar, mounting an internal top bar clears
        // only top avoidance while preserving bottom-left corner clearance.
        let both_left_corners = TerminalSheetCorners {
            bottom: true,
            ..top_left_corner
        };
        assert_eq!(
            both_left_corners.resolve(1.0, 1.0, true),
            TerminalEdgeInsets {
                top: 1.0,
                bottom: 6.0,
                left: 6.0,
                right: 1.0,
            }
        );
        // User padding wider than the corner clearance is never reduced.
        assert_eq!(
            top_left_corner.resolve(12.0, 10.0, false),
            TerminalEdgeInsets {
                top: 10.0,
                bottom: 10.0,
                left: 12.0,
                right: 12.0,
            }
        );
        // Classic / Zen / detached surfaces pass zero clearance.
        assert_eq!(
            TerminalSheetCorners {
                clearance: 0.0,
                ..both_left_corners
            }
            .resolve(1.0, 1.0, false),
            TerminalEdgeInsets {
                top: 1.0,
                bottom: 1.0,
                left: 1.0,
                right: 1.0,
            }
        );
    }
}
