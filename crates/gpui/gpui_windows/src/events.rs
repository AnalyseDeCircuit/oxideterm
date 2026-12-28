// OxideTerm modification: recover pointer state, complete hit testing, and pace draw wakeups.

use std::{cell::Cell, rc::Rc, sync::atomic::Ordering};

use anyhow::Context as _;
use gpui_util::ResultExt;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::SystemServices::*,
        UI::{
            Controls::*,
            HiDpi::*,
            Input::{Ime::*, KeyboardAndMouse::*},
            WindowsAndMessaging::*,
        },
    },
    core::PCWSTR,
};

#[cfg(feature = "d3d11")]
use crate::graphics::GraphicsSession;
use crate::*;
use gpui::*;

pub(crate) const WM_GPUI_CURSOR_STYLE_CHANGED: u32 = WM_USER + 1;
pub(crate) const WM_GPUI_TASK_DISPATCHED_ON_MAIN_THREAD: u32 = WM_USER + 3;
pub(crate) const WM_GPUI_DOCK_MENU_ACTION: u32 = WM_USER + 4;
pub(crate) const WM_GPUI_FORCE_UPDATE_WINDOW: u32 = WM_USER + 5;
pub(crate) const WM_GPUI_KEYBOARD_LAYOUT_CHANGED: u32 = WM_USER + 6;
pub(crate) const WM_GPUI_GPU_DEVICE_LOST: u32 = WM_USER + 7;
pub(crate) const WM_GPUI_DISPLAYS_CHANGED: u32 = WM_USER + 10;
pub(crate) const WM_GPUI_END_SESSION: u32 = WM_USER + 9;
pub(crate) const WM_GPUI_REQUEST_FRAME: u32 = WM_USER + 12;
pub(crate) const WM_GPUI_MOUSE_CAPTURE_LOST: u32 = WM_USER + 13;
pub(crate) const WM_GPUI_PRESENTABILITY_CHANGED: u32 = WM_USER + 14;

const SIZE_MOVE_LOOP_TIMER_ID: usize = 1;

fn wheel_delta(detents: f32, amount: u32, horizontal: bool) -> ScrollDelta {
    let axis = |value| {
        if horizontal {
            point(value, 0.)
        } else {
            point(0., value)
        }
    };
    // SPI_GETWHEELSCROLLLINES returns WHEEL_PAGESCROLL (UINT_MAX), not a line count.
    if amount == u32::MAX {
        ScrollDelta::Pages(axis(detents))
    } else {
        ScrollDelta::Lines(axis(detents * amount as f32))
    }
}

fn pressed_mouse_button(flags: MODIFIERKEYS_FLAGS) -> Option<MouseButton> {
    if flags.contains(MK_LBUTTON) {
        Some(MouseButton::Left)
    } else if flags.contains(MK_RBUTTON) {
        Some(MouseButton::Right)
    } else if flags.contains(MK_MBUTTON) {
        Some(MouseButton::Middle)
    } else if flags.contains(MK_XBUTTON1) {
        Some(MouseButton::Navigate(NavigationDirection::Back))
    } else if flags.contains(MK_XBUTTON2) {
        Some(MouseButton::Navigate(NavigationDirection::Forward))
    } else {
        None
    }
}

fn mouse_button_is_pressed(flags: MODIFIERKEYS_FLAGS, button: MouseButton) -> bool {
    match button {
        MouseButton::Left => flags.contains(MK_LBUTTON),
        MouseButton::Right => flags.contains(MK_RBUTTON),
        MouseButton::Middle => flags.contains(MK_MBUTTON),
        MouseButton::Navigate(NavigationDirection::Back) => flags.contains(MK_XBUTTON1),
        MouseButton::Navigate(NavigationDirection::Forward) => flags.contains(MK_XBUTTON2),
    }
}

/// Coordinates window draws on the UI thread. Owned by the platform and
/// shared with every window (like `WindowsPlatformState::cursor_visible`),
/// because the coordination is inherently cross-window: while window A is
/// drawing, a re-entrant paint request for window B must be deferred.
pub(crate) struct DrawCoordinator {
    /// Whether some window is currently inside `draw_window`. Win32 can
    /// re-enter the window procedure while a draw is in progress (e.g.
    /// cross-thread `SendMessage` dispatch during message pumping, or modal
    /// message loops entered by COM calls), and drawing re-entrantly would
    /// nest GPUI draws. Nested draws are wasted work whose output is
    /// immediately redrawn, so we defer them instead.
    drawing: Cell<bool>,
}

impl DrawCoordinator {
    pub(crate) fn new() -> Self {
        Self {
            drawing: Cell::new(false),
        }
    }

    pub(crate) fn is_drawing(&self) -> bool {
        self.drawing.get()
    }

    pub(crate) fn request_frame(
        &self,
        hwnd: HWND,
        pending: &Cell<bool>,
    ) -> windows::core::Result<()> {
        // Animation callbacks run inside draw_window. Posting from that span would
        // keep posted messages ahead of Win32 input forever. The existing vsync
        // provider invalidates the windows for the next frame after this draw ends.
        if self.drawing.get() || pending.replace(true) {
            return Ok(());
        }
        unsafe { PostMessageW(Some(hwnd), WM_GPUI_REQUEST_FRAME, WPARAM(0), LPARAM(0)) }
            .inspect_err(|_| pending.set(false))
    }

    fn try_begin_draw(&self) -> Option<DrawWindowGuard<'_>> {
        // This only covers the `draw_window` span (which extends past the GPUI
        // draw, through presentation and IME updates). Requests that arrive
        // re-entrantly during GPUI-initiated draws (e.g. key dispatch or
        // opening a window draws synchronously) are deferred by GPUI's
        // `on_request_frame` callback itself, which no-ops in that case.
        if self.drawing.get() {
            None
        } else {
            self.drawing.set(true);
            Some(DrawWindowGuard { coordinator: self })
        }
    }
}

struct DrawWindowGuard<'a> {
    coordinator: &'a DrawCoordinator,
}

impl Drop for DrawWindowGuard<'_> {
    fn drop(&mut self) {
        self.coordinator.drawing.set(false);
    }
}

impl WindowsWindowInner {
    pub(crate) fn handle_msg(
        self: &Rc<Self>,
        handle: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let handled = match msg {
            // `DefWindowProc` answers `MA_NOACTIVATE` for a left click on `HTCAPTION`.
            // The activation is only triggered when `DefWindowProc` handles the following `WM_NCLBUTTONDOWN`.
            // The GPUI event is dispatched in between, so a click handler runs while `active_window` is still
            // whichever window was active before the click. If that handler consumes the
            // press, `DefWindowProc` never sees it, so the window is never activated at all.
            // So, let's eagerly activate the window.
            WM_MOUSEACTIVATE => Some(MA_ACTIVATE as isize),
            WM_ACTIVATE => self.handle_activate_msg(wparam),
            WM_CANCELMODE => self.handle_cancel_mode_msg(handle),
            WM_CAPTURECHANGED => self.handle_capture_changed_msg(handle),
            WM_CREATE => self.handle_create_msg(handle),
            WM_MOVE => self.handle_move_msg(handle, lparam),
            WM_SIZE => self.handle_size_msg(wparam, lparam),
            WM_GETMINMAXINFO => self.handle_get_min_max_info_msg(lparam),
            WM_ENTERSIZEMOVE | WM_ENTERMENULOOP => self.handle_size_move_loop(handle),
            WM_EXITSIZEMOVE | WM_EXITMENULOOP => self.handle_size_move_loop_exit(handle),
            WM_TIMER => self.handle_timer_msg(handle, wparam),
            WM_NCCALCSIZE => self.handle_calc_client_size(handle, wparam, lparam),
            WM_DPICHANGED => self.handle_dpi_changed_msg(handle, wparam, lparam),
            WM_DISPLAYCHANGE => self.handle_display_change_msg(handle),
            WM_NCHITTEST => self.handle_hit_test_msg(handle, lparam),
            WM_PAINT => self.handle_paint_msg(handle),
            WM_CLOSE => self.handle_close_msg(),
            WM_DESTROY => self.handle_destroy_msg(),
            WM_MOUSEMOVE => self.handle_mouse_move_msg(handle, lparam, wparam),
            WM_MOUSELEAVE | WM_NCMOUSELEAVE => self.handle_mouse_leave_msg(),
            WM_NCMOUSEMOVE => self.handle_nc_mouse_move_msg(handle, lparam),
            // Treat double click as a second single click, since we track the double clicks ourselves.
            // If you don't interact with any elements, this will fall through to the windows default
            // behavior of toggling whether the window is maximized.
            WM_NCLBUTTONDBLCLK | WM_NCLBUTTONDOWN => {
                self.handle_nc_mouse_down_msg(handle, MouseButton::Left, wparam, lparam)
            }
            WM_NCRBUTTONDOWN => {
                self.handle_nc_mouse_down_msg(handle, MouseButton::Right, wparam, lparam)
            }
            WM_NCMBUTTONDOWN => {
                self.handle_nc_mouse_down_msg(handle, MouseButton::Middle, wparam, lparam)
            }
            WM_NCLBUTTONUP => {
                self.handle_nc_mouse_up_msg(handle, MouseButton::Left, wparam, lparam)
            }
            WM_NCRBUTTONUP => {
                self.handle_nc_mouse_up_msg(handle, MouseButton::Right, wparam, lparam)
            }
            WM_NCMBUTTONUP => {
                self.handle_nc_mouse_up_msg(handle, MouseButton::Middle, wparam, lparam)
            }
            WM_LBUTTONDOWN => self.handle_mouse_down_msg(handle, MouseButton::Left, lparam),
            WM_RBUTTONDOWN => self.handle_mouse_down_msg(handle, MouseButton::Right, lparam),
            WM_MBUTTONDOWN => self.handle_mouse_down_msg(handle, MouseButton::Middle, lparam),
            WM_XBUTTONDOWN => {
                self.handle_xbutton_msg(handle, wparam, lparam, Self::handle_mouse_down_msg)
            }
            WM_LBUTTONUP => self.handle_mouse_up_msg(handle, MouseButton::Left, lparam),
            WM_RBUTTONUP => self.handle_mouse_up_msg(handle, MouseButton::Right, lparam),
            WM_MBUTTONUP => self.handle_mouse_up_msg(handle, MouseButton::Middle, lparam),
            WM_XBUTTONUP => {
                self.handle_xbutton_msg(handle, wparam, lparam, Self::handle_mouse_up_msg)
            }
            WM_MOUSEWHEEL => self.handle_mouse_wheel_msg(handle, wparam, lparam),
            WM_MOUSEHWHEEL => self.handle_mouse_horizontal_wheel_msg(handle, wparam, lparam),
            WM_SYSKEYUP => self.handle_syskeyup_msg(wparam, lparam),
            WM_KEYUP => self.handle_keyup_msg(wparam, lparam),
            WM_CHAR => self.handle_char_msg(wparam),
            WM_IME_STARTCOMPOSITION => self.handle_ime_position(handle),
            WM_IME_COMPOSITION => self.handle_ime_composition(handle, lparam),
            WM_SETCURSOR => self.handle_set_cursor(handle, lparam),
            WM_SETTINGCHANGE => self.handle_system_settings_changed(handle, wparam, lparam),
            WM_INPUTLANGCHANGE => self.handle_input_language_changed(),
            WM_SHOWWINDOW => self.handle_window_visibility_changed(handle, wparam),
            WM_GPUI_REQUEST_FRAME => {
                self.state.frame_request_pending.set(false);
                self.draw_window(handle, false)
            }
            WM_GPUI_MOUSE_CAPTURE_LOST => self.handle_deferred_capture_lost_msg(handle),
            DM_POINTERHITTEST => self.handle_dm_pointer_hit_test(wparam),
            WM_GETOBJECT => self.handle_wm_getobject(wparam, lparam),
            WM_GPUI_PRESENTABILITY_CHANGED => self.handle_presentability_changed(wparam),
            WM_GPUI_CURSOR_STYLE_CHANGED | WM_GPUI_FORCE_UPDATE_WINDOW => {
                self.handle_gpui_events(handle, msg, wparam, lparam)
            }
            #[cfg(feature = "d3d11")]
            WM_GPUI_GPU_DEVICE_LOST => self.handle_gpui_events(handle, msg, wparam, lparam),
            _ => None,
        };
        if let Some(n) = handled {
            LRESULT(n)
        } else {
            unsafe { DefWindowProcW(handle, msg, wparam, lparam) }
        }
    }

    fn handle_move_msg(self: &Rc<Self>, handle: HWND, lparam: LPARAM) -> Option<isize> {
        let origin = logical_point(
            lparam.signed_loword() as f32,
            lparam.signed_hiword() as f32,
            self.state.scale_factor.get(),
        );
        self.state.origin.set(origin);
        let size = self.state.logical_size.get();
        let center_x = origin.x.as_f32() + size.width.as_f32() / 2.;
        let center_y = origin.y.as_f32() + size.height.as_f32() / 2.;
        let monitor_bounds = self.state.display.get().bounds();
        if center_x < monitor_bounds.left().as_f32()
            || center_x > monitor_bounds.right().as_f32()
            || center_y < monitor_bounds.top().as_f32()
            || center_y > monitor_bounds.bottom().as_f32()
        {
            // center of the window may have moved to another monitor
            let monitor = unsafe { MonitorFromWindow(handle, MONITOR_DEFAULTTONULL) };
            // minimize the window can trigger this event too, in this case,
            // monitor is invalid, we do nothing.
            if !monitor.is_invalid() && self.state.display.get().handle != monitor {
                // we will get the same monitor if we only have one
                self.set_display(WindowsDisplay::new(
                    WindowsDisplay::display_id_for_monitor(monitor),
                )?);
            }
        }
        if let Some(mut callback) = self.state.callbacks.moved.take() {
            callback();
            self.state.callbacks.moved.set(Some(callback));
        }
        Some(0)
    }

    fn handle_get_min_max_info_msg(&self, lparam: LPARAM) -> Option<isize> {
        let min_size = self.state.min_size?;
        let scale_factor = self.state.scale_factor.get();
        let boarder_offset = &self.state.border_offset;

        unsafe {
            let minmax_info = &mut *(lparam.0 as *mut MINMAXINFO);
            minmax_info.ptMinTrackSize.x = min_size.width.scale(scale_factor).as_f32() as i32
                + boarder_offset.width_offset.get();
            minmax_info.ptMinTrackSize.y = min_size.height.scale(scale_factor).as_f32() as i32
                + boarder_offset.height_offset.get();
        }
        Some(0)
    }

    fn handle_size_msg(self: &Rc<Self>, wparam: WPARAM, lparam: LPARAM) -> Option<isize> {
        // Minimizing and restoring both arrive as `WM_SIZE`; the deferred report
        // reads `IsIconic` at delivery, so one call covers both directions.
        self.report_visibility();

        // Don't resize the renderer when the window is minimized, but record that it was minimized so
        // that on restore the swap chain can be recreated via `update_drawable_size_even_if_unchanged`.
        if wparam.0 == SIZE_MINIMIZED as usize {
            self.state
                .restore_from_minimized
                .set(self.state.callbacks.request_frame.take());
            return Some(0);
        }

        let width = lparam.loword().max(1) as i32;
        let height = lparam.hiword().max(1) as i32;
        let new_size = size(DevicePixels(width), DevicePixels(height));

        let scale_factor = self.state.scale_factor.get();
        let mut should_resize_renderer = false;
        if let Some(restore_from_minimized) = self.state.restore_from_minimized.take() {
            self.state
                .callbacks
                .request_frame
                .set(Some(restore_from_minimized));
        } else {
            should_resize_renderer = true;
        }

        self.handle_size_change(new_size, scale_factor, should_resize_renderer);
        Some(0)
    }

    fn handle_size_change(
        &self,
        device_size: Size<DevicePixels>,
        scale_factor: f32,
        should_resize_renderer: bool,
    ) {
        let new_logical_size = device_size.to_pixels(scale_factor);

        self.state.logical_size.set(new_logical_size);
        if should_resize_renderer {
            self.state.renderer.borrow_mut().resize(device_size);
        }

        if let Some(mut callback) = self.state.callbacks.resize.take() {
            callback(new_logical_size, scale_factor);
            self.state.callbacks.resize.set(Some(callback));
        }
    }

    fn handle_size_move_loop(&self, handle: HWND) -> Option<isize> {
        unsafe {
            let ret = SetTimer(
                Some(handle),
                SIZE_MOVE_LOOP_TIMER_ID,
                USER_TIMER_MINIMUM,
                None,
            );
            if ret == 0 {
                log::error!(
                    "unable to create timer: {}",
                    std::io::Error::last_os_error()
                );
            }
        }
        None
    }

    fn handle_size_move_loop_exit(&self, handle: HWND) -> Option<isize> {
        // emulating winit to support dragging a window
        // https://github.com/rust-windowing/winit/blob/9674d8ceef6976326fe9583a81f2e684daac05d6/winit-win32/src/event_loop.rs#L1234-L1243
        if self.state.dragging.get() {
            self.state.dragging.set(false);
            let _ = unsafe { PostMessageW(Some(handle), WM_LBUTTONUP, WPARAM(0), LPARAM(0)) };
        }

        unsafe {
            KillTimer(Some(handle), SIZE_MOVE_LOOP_TIMER_ID).log_err();
        }
        None
    }

    fn handle_timer_msg(&self, handle: HWND, wparam: WPARAM) -> Option<isize> {
        if wparam.0 == SIZE_MOVE_LOOP_TIMER_ID {
            let mut runnables = self.main_receiver.clone().try_iter();
            while let Some(Ok(runnable)) = runnables.next() {
                WindowsDispatcher::execute_runnable(runnable);
            }
            self.handle_paint_msg(handle)
        } else {
            None
        }
    }

    fn handle_paint_msg(&self, handle: HWND) -> Option<isize> {
        self.draw_window(handle, false)
    }

    fn handle_close_msg(&self) -> Option<isize> {
        if let Some(mut callback) = self.state.callbacks.should_close.take() {
            let should_close = callback();
            self.state.callbacks.should_close.set(Some(callback));
            if !should_close {
                return Some(0);
            }
        }

        // DefWindowProcW would destroy the HWND before GPUI processes the close.
        // Leave native destruction to WindowsWindow::drop.
        if let Some(callback) = self.state.callbacks.close.take() {
            callback();
        }
        Some(0)
    }

    fn handle_destroy_msg(&self) -> Option<isize> {
        self.destroyed.set(true);
        // Windows also destroys owned windows when their owner is destroyed.
        self.unregister();
        let callback = { self.state.callbacks.close.take() };
        // Re-enable parent window if this was a modal dialog
        if let Some(parent_hwnd) = self.parent_hwnd {
            unsafe {
                let _ = EnableWindow(parent_hwnd, true);
                let _ = SetForegroundWindow(parent_hwnd);
            }
        }

        if let Some(callback) = callback {
            callback();
        }
        Some(0)
    }

    fn handle_mouse_move_msg(&self, handle: HWND, lparam: LPARAM, wparam: WPARAM) -> Option<isize> {
        self.start_tracking_mouse(handle, TME_LEAVE);
        self.restore_cursor_after_hide();

        let button_flags = MODIFIERKEYS_FLAGS(wparam.loword() as u32);
        let pressed_button = pressed_mouse_button(button_flags);
        let x = lparam.signed_loword() as f32;
        let y = lparam.signed_hiword() as f32;
        if let Some(captured_button) = self.state.captured_mouse_button.get()
            && !mouse_button_is_pressed(button_flags, captured_button)
        {
            // Win32 can omit both the matching button-up and capture-loss
            // notification around nested native loops. The message flags are
            // authoritative, so unwind GPUI before dispatching this move.
            self.state.captured_mouse_button.set(None);
            if self.state.pending_capture_lost.get() == Some(captured_button) {
                self.state.pending_capture_lost.set(None);
            }
            unsafe { ReleaseCapture().log_err() };
            self.dispatch_mouse_up(handle, captured_button, x, y);
        }

        if self.state.relative_mouse_active.get() {
            // A capture keeps the pointer anchored at the client centre and
            // warps it back after every move, so the offset from the anchor is
            // exactly this move's motion. Reading the cursor position instead
            // of raw device counts preserves the system pointer speed and
            // acceleration the user configured.
            let anchor = self.state.relative_mouse_anchor.get();
            let mut current = POINT::default();
            if unsafe { GetCursorPos(&mut current) }.is_ok() {
                let (dx, dy) = (current.x - anchor.x, current.y - anchor.y);
                if (dx != 0 || dy != 0)
                    && let Some(mut callback) = self.state.callbacks.input.take()
                {
                    callback(PlatformInput::MouseMove(MouseMoveEvent {
                        position: self.state.relative_mouse_position.get(),
                        relative_delta: Some(point(px(dx as f32), px(dy as f32))),
                        pressed_button,
                        modifiers: current_modifiers(),
                    }));
                    self.state.callbacks.input.set(Some(callback));
                }
                // Warping also reports a zero-delta move here; it is swallowed
                // by the branch above and never reaches the app.
                unsafe { SetCursorPos(anchor.x, anchor.y).log_err() };
            }
            return Some(0);
        }

        let scale_factor = self.state.scale_factor.get();
        let new_position = logical_point(x, y, scale_factor);

        // Suppress synthetic WM_MOUSEMOVE events that Windows fires when a window
        // repaints under the cursor (e.g. command palette opening). These are not
        // real mouse movements and should not move the editor cursor or clobber
        // selections. A real move always has a different position OR a button held.
        if pressed_button.is_none() && new_position == self.state.mouse_position.get() {
            return Some(1);
        }
        self.state.mouse_position.set(new_position);

        let Some(mut func) = self.state.callbacks.input.take() else {
            return Some(1);
        };

        let input = PlatformInput::MouseMove(MouseMoveEvent {
            relative_delta: None,
            position: new_position,
            pressed_button,
            modifiers: current_modifiers(),
        });
        let handled = !func(input).propagate;
        self.state.callbacks.input.set(Some(func));
        if handled { Some(0) } else { Some(1) }
    }

    fn handle_mouse_leave_msg(&self) -> Option<isize> {
        self.state.hovered.set(false);
        // GPUI owns non-client caption actions, so leaving the window must also
        // cancel a press that may never receive WM_NCLBUTTONUP outside our HWND.
        self.state.nc_button_pressed.set(None);
        // The next window's `WM_SETCURSOR` picks its own cursor, so we just clear
        // the flag for tight `is_cursor_visible()` semantics.
        self.state.cursor_visible.store(true, Ordering::Relaxed);
        if let Some(mut callback) = self.state.callbacks.hovered_status_change.take() {
            callback(false);
            self.state
                .callbacks
                .hovered_status_change
                .set(Some(callback));
        }

        Some(0)
    }

    fn handle_syskeyup_msg(&self, wparam: WPARAM, lparam: LPARAM) -> Option<isize> {
        let mut native = native_key(wparam, lparam);
        let input = handle_key_event(wparam, lparam, &self.state, &mut native, |keystroke, _| {
            PlatformInput::KeyUp(KeyUpEvent { keystroke })
        })?;
        let mut func = self.state.callbacks.input.take()?;

        native.dispatch(|| func(input));
        self.state.callbacks.input.set(Some(func));

        // Always return 0 to indicate that the message was handled, so we could properly handle `ModifiersChanged` event.
        Some(0)
    }

    // It's a known bug that you can't trigger `ctrl-shift-0`. See:
    // https://superuser.com/questions/1455762/ctrl-shift-number-key-combination-has-stopped-working-for-a-few-numbers
    pub(crate) fn handle_keydown_msg(&self, wparam: WPARAM, lparam: LPARAM) -> Option<isize> {
        let mut native = native_key(wparam, lparam);
        let Some(input) = handle_key_event(
            wparam,
            lparam,
            &self.state,
            &mut native,
            |keystroke, prefer_character_input| {
                PlatformInput::KeyDown(KeyDownEvent {
                    keystroke,
                    is_held: lparam.0 & (0x1 << 30) > 0,
                    prefer_character_input,
                })
            },
        ) else {
            return Some(1);
        };

        let Some(mut func) = self.state.callbacks.input.take() else {
            return Some(1);
        };

        let handled = !native.dispatch(|| func(input)).propagate;

        self.state.callbacks.input.set(Some(func));

        if handled { Some(0) } else { Some(1) }
    }

    fn handle_keyup_msg(&self, wparam: WPARAM, lparam: LPARAM) -> Option<isize> {
        let mut native = native_key(wparam, lparam);
        let Some(input) =
            handle_key_event(wparam, lparam, &self.state, &mut native, |keystroke, _| {
                PlatformInput::KeyUp(KeyUpEvent { keystroke })
            })
        else {
            return Some(1);
        };

        let Some(mut func) = self.state.callbacks.input.take() else {
            return Some(1);
        };

        let handled = !native.dispatch(|| func(input)).propagate;
        self.state.callbacks.input.set(Some(func));

        if handled { Some(0) } else { Some(1) }
    }

    fn handle_char_msg(&self, wparam: WPARAM) -> Option<isize> {
        let input = self.parse_char_message(wparam)?;
        self.with_input_handler(|input_handler| {
            input_handler.replace_text_in_range(None, &input);
        });

        Some(0)
    }

    fn handle_mouse_down_msg(
        &self,
        handle: HWND,
        button: MouseButton,
        lparam: LPARAM,
    ) -> Option<isize> {
        let Some(mut func) = self.state.callbacks.input.take() else {
            return Some(1);
        };
        unsafe { SetCapture(handle) };
        self.state.captured_mouse_button.set(Some(button));
        let x = lparam.signed_loword();
        let y = lparam.signed_hiword();
        let physical_point = point(DevicePixels(x as i32), DevicePixels(y as i32));
        let click_count = self.state.click_state.update(button, physical_point);
        let scale_factor = self.state.scale_factor.get();

        let input = PlatformInput::MouseDown(MouseDownEvent {
            button,
            position: logical_point(x as f32, y as f32, scale_factor),
            modifiers: current_modifiers(),
            click_count,
            first_mouse: false,
        });
        let handled = !func(input).propagate;
        self.state.callbacks.input.set(Some(func));

        if handled { Some(0) } else { Some(1) }
    }

    fn handle_mouse_up_msg(
        &self,
        handle: HWND,
        button: MouseButton,
        lparam: LPARAM,
    ) -> Option<isize> {
        self.state.captured_mouse_button.set(None);
        if self.state.pending_capture_lost.get() == Some(button) {
            self.state.pending_capture_lost.set(None);
        }
        unsafe { ReleaseCapture().log_err() };

        let x = lparam.signed_loword() as f32;
        let y = lparam.signed_hiword() as f32;
        self.dispatch_mouse_up(handle, button, x, y)
    }

    fn handle_cancel_mode_msg(&self, handle: HWND) -> Option<isize> {
        self.queue_capture_lost(handle);
        unsafe { ReleaseCapture().log_err() };
        Some(0)
    }

    fn handle_capture_changed_msg(&self, handle: HWND) -> Option<isize> {
        self.queue_capture_lost(handle);
        Some(0)
    }

    fn queue_capture_lost(&self, handle: HWND) {
        let Some(button) = self.state.captured_mouse_button.take() else {
            return;
        };
        if self
            .state
            .pending_capture_lost
            .replace(Some(button))
            .is_none()
        {
            // Capture loss can arrive re-entrantly while GPUI's input callback is borrowed.
            // Defer one synthetic release so logical hitboxes, drags, and text selection unwind.
            unsafe {
                PostMessageW(
                    Some(handle),
                    WM_GPUI_MOUSE_CAPTURE_LOST,
                    WPARAM::default(),
                    LPARAM::default(),
                )
            }
            .log_err();
        }
    }

    fn handle_deferred_capture_lost_msg(&self, handle: HWND) -> Option<isize> {
        let Some(button) = self.state.pending_capture_lost.take() else {
            return Some(0);
        };
        let mut cursor_point = POINT::default();
        unsafe {
            GetCursorPos(&mut cursor_point).log_err();
            ScreenToClient(handle, &mut cursor_point).ok().log_err();
        }
        self.dispatch_mouse_up(handle, button, cursor_point.x as f32, cursor_point.y as f32)
    }

    fn dispatch_mouse_up(
        &self,
        handle: HWND,
        button: MouseButton,
        x: f32,
        y: f32,
    ) -> Option<isize> {
        let Some(mut func) = self.state.callbacks.input.take() else {
            // A native nested message loop can temporarily borrow the input callback.
            // Retain one pending release and retry after the current dispatch unwinds.
            if self
                .state
                .pending_capture_lost
                .replace(Some(button))
                .is_none()
            {
                unsafe {
                    PostMessageW(
                        Some(handle),
                        WM_GPUI_MOUSE_CAPTURE_LOST,
                        WPARAM::default(),
                        LPARAM::default(),
                    )
                }
                .log_err();
            }
            return Some(1);
        };
        let click_count = self.state.click_state.current_count.get();
        let scale_factor = self.state.scale_factor.get();

        let input = PlatformInput::MouseUp(MouseUpEvent {
            button,
            position: logical_point(x, y, scale_factor),
            modifiers: current_modifiers(),
            click_count,
        });
        let handled = !func(input).propagate;
        self.state.callbacks.input.set(Some(func));

        if handled { Some(0) } else { Some(1) }
    }

    fn handle_xbutton_msg(
        &self,
        handle: HWND,
        wparam: WPARAM,
        lparam: LPARAM,
        handler: impl Fn(&Self, HWND, MouseButton, LPARAM) -> Option<isize>,
    ) -> Option<isize> {
        let nav_dir = match wparam.hiword() {
            XBUTTON1 => NavigationDirection::Back,
            XBUTTON2 => NavigationDirection::Forward,
            _ => return Some(1),
        };
        handler(self, handle, MouseButton::Navigate(nav_dir), lparam)
    }

    fn handle_mouse_wheel_msg(
        &self,
        handle: HWND,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<isize> {
        let modifiers = current_modifiers();

        let Some(mut func) = self.state.callbacks.input.take() else {
            return Some(1);
        };
        let scale_factor = self.state.scale_factor.get();
        let wheel_scroll_amount = match modifiers.shift {
            true => self
                .system_settings()
                .mouse_wheel_settings
                .wheel_scroll_chars
                .get(),
            false => self
                .system_settings()
                .mouse_wheel_settings
                .wheel_scroll_lines
                .get(),
        };

        let detents = wparam.signed_hiword() as f32 / WHEEL_DELTA as f32;
        let mut cursor_point = POINT {
            x: lparam.signed_loword().into(),
            y: lparam.signed_hiword().into(),
        };
        unsafe { ScreenToClient(handle, &mut cursor_point).ok().log_err() };
        let input = PlatformInput::Scroll(ScrollEvent {
            position: logical_point(cursor_point.x as f32, cursor_point.y as f32, scale_factor),
            delta: wheel_delta(detents, wheel_scroll_amount, modifiers.shift),
            modifiers,
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        let handled = !func(input).propagate;
        self.state.callbacks.input.set(Some(func));

        if handled { Some(0) } else { Some(1) }
    }

    fn handle_mouse_horizontal_wheel_msg(
        &self,
        handle: HWND,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<isize> {
        let Some(mut func) = self.state.callbacks.input.take() else {
            return Some(1);
        };
        let scale_factor = self.state.scale_factor.get();
        let wheel_scroll_chars = self
            .system_settings()
            .mouse_wheel_settings
            .wheel_scroll_chars
            .get();

        let detents = -wparam.signed_hiword() as f32 / WHEEL_DELTA as f32;
        let mut cursor_point = POINT {
            x: lparam.signed_loword().into(),
            y: lparam.signed_hiword().into(),
        };
        unsafe { ScreenToClient(handle, &mut cursor_point).ok().log_err() };
        let event = PlatformInput::Scroll(ScrollEvent {
            position: logical_point(cursor_point.x as f32, cursor_point.y as f32, scale_factor),
            delta: wheel_delta(detents, wheel_scroll_chars, true),
            modifiers: current_modifiers(),
            touch_phase: TouchPhase::Moved,
            source: ScrollSource::Pointer,
        });
        let handled = !func(event).propagate;
        self.state.callbacks.input.set(Some(func));

        if handled { Some(0) } else { Some(1) }
    }

    fn retrieve_caret_position(&self) -> Option<POINT> {
        self.with_input_handler_and_scale_factor(|input_handler, scale_factor| {
            let caret_range = input_handler.selected_text_range(false)?;
            let caret_position = input_handler.bounds_for_range(caret_range.range)?;
            Some(POINT {
                // logical to physical
                x: (caret_position.origin.x.as_f32() * scale_factor) as i32,
                y: (caret_position.origin.y.as_f32() * scale_factor) as i32
                    + ((caret_position.size.height.as_f32() * scale_factor) as i32 / 2),
            })
        })
    }

    fn handle_ime_position(&self, handle: HWND) -> Option<isize> {
        if let Some(caret_position) = self.retrieve_caret_position() {
            self.update_ime_position(handle, caret_position);
        }
        Some(0)
    }

    pub(crate) fn update_ime_position(&self, handle: HWND, caret_position: POINT) {
        let Some(ctx) = ImeContext::get(handle) else {
            return;
        };
        unsafe {
            ImmSetCompositionWindow(
                *ctx,
                &COMPOSITIONFORM {
                    dwStyle: CFS_POINT,
                    ptCurrentPos: caret_position,
                    ..Default::default()
                },
            )
            .ok()
            .log_err();

            ImmSetCandidateWindow(
                *ctx,
                &CANDIDATEFORM {
                    dwStyle: CFS_CANDIDATEPOS,
                    ptCurrentPos: caret_position,
                    ..Default::default()
                },
            )
            .ok()
            .log_err();
        }
    }

    fn update_ime_enabled(&self, handle: HWND) {
        let (ime_enabled, secure) = self
            .with_input_handler(|handler| {
                let secure = handler.is_secure();
                (!secure && handler.query_accepts_text_input(), secure)
            })
            .unwrap_or_default();
        if ime_enabled == self.state.ime_enabled.get() {
            return;
        }
        self.state.ime_enabled.set(ime_enabled);
        unsafe {
            if ime_enabled {
                ImmAssociateContextEx(handle, HIMC::default(), IACE_DEFAULT)
                    .ok()
                    .log_err();
            } else {
                // The IME context is per-thread, so without this check a change in this
                // window's text input state could commit an IME composition happening in another window.
                if GetFocus() == handle
                    && let Some(ctx) = ImeContext::get(handle)
                {
                    // A late result belongs to the previous field, not the password.
                    let action = if secure { CPS_CANCEL } else { CPS_COMPLETE };
                    ImmNotifyIME(*ctx, NI_COMPOSITIONSTR, action, 0)
                        .ok()
                        .log_err();
                }
                ImmAssociateContextEx(handle, HIMC::default(), 0)
                    .ok()
                    .log_err();
            }
        }
    }

    fn handle_ime_composition(&self, handle: HWND, lparam: LPARAM) -> Option<isize> {
        if self.with_input_handler(|handler| handler.is_secure()) == Some(true) {
            return Some(0);
        }
        let ctx = ImeContext::get(handle)?;
        self.handle_ime_composition_inner(*ctx, lparam)
    }

    fn handle_ime_composition_inner(&self, ctx: HIMC, lparam: LPARAM) -> Option<isize> {
        let lparam = lparam.0 as u32;
        if lparam == 0 {
            // Japanese IME may send this message with lparam = 0, which indicates that
            // there is no composition string.
            self.with_input_handler(|input_handler| {
                input_handler.replace_text_in_range(None, "");
            })?;
            Some(0)
        } else {
            if lparam & GCS_RESULTSTR.0 > 0 {
                let comp_result = parse_ime_composition_string(ctx, GCS_RESULTSTR)?;
                self.with_input_handler(|input_handler| {
                    input_handler
                        .replace_text_in_range(None, &String::from_utf16_lossy(&comp_result));
                })?;
            }
            if lparam & GCS_COMPSTR.0 > 0 {
                let comp_string = parse_ime_composition_string(ctx, GCS_COMPSTR)?;
                let caret_pos =
                    (!comp_string.is_empty() && lparam & GCS_CURSORPOS.0 > 0).then(|| {
                        let pos = retrieve_composition_cursor_position(ctx)
                            .filter(|&pos| {
                                pos <= comp_string.len() && should_use_ime_cursor_position(ctx, pos)
                            })
                            .unwrap_or(comp_string.len());
                        pos..pos
                    });
                self.with_input_handler(|input_handler| {
                    input_handler.replace_and_mark_text_in_range(
                        None,
                        &String::from_utf16_lossy(&comp_string),
                        caret_pos,
                    );
                })?;
            }
            if lparam & (GCS_RESULTSTR.0 | GCS_COMPSTR.0) > 0 {
                return Some(0);
            }

            // currently, we don't care other stuff
            None
        }
    }

    fn handle_calc_client_size(
        &self,
        handle: HWND,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<isize> {
        if !self.hide_title_bar || self.state.is_fullscreen() || wparam.0 == 0 {
            return None;
        }

        unsafe {
            let params = lparam.0 as *mut NCCALCSIZE_PARAMS;
            let saved_top = (*params).rgrc[0].top;
            let result = DefWindowProcW(handle, WM_NCCALCSIZE, wparam, lparam);
            (*params).rgrc[0].top = saved_top;
            if self.state.is_maximized() {
                let dpi = GetDpiForWindow(handle);
                (*params).rgrc[0].top += get_frame_thicknessx(dpi);
            }
            Some(result.0 as isize)
        }
    }

    fn handle_activate_msg(self: &Rc<Self>, wparam: WPARAM) -> Option<isize> {
        let activated = wparam.loword() > 0;

        let events = self
            .state
            .a11y
            .try_borrow_mut()
            .ok()
            .and_then(|mut a11y| a11y.as_mut()?.adapter.update_window_focus_state(activated));
        if let Some(events) = events {
            events.raise();
        }

        let this = self.clone();

        if !activated {
            this.state.release_relative_mouse();
            this.state.cursor_visible.store(true, Ordering::Relaxed);
        }

        // When the window is activated (gains focus), reset the modifier tracking state.
        // This fixes the issue where Alt-Tab away and back leaves stale modifier state
        // (especially the Alt key) because Windows doesn't always send key-up events to
        // windows that have lost focus.
        if activated {
            this.state.last_reported_modifiers.set(None);
            this.state.last_reported_capslock.set(None);
        }

        self.executor
            .spawn(async move {
                // Defer input dispatch alongside active_status_change because Win32 can send
                // WM_ACTIVATE synchronously during window mutations while GPUI borrows App.
                if activated {
                    if let Some(mut func) = this.state.callbacks.input.take() {
                        let input = PlatformInput::ModifiersChanged(ModifiersChangedEvent {
                            modifiers: current_modifiers(),
                            capslock: current_capslock(),
                        });
                        func(input);
                        this.state.callbacks.input.set(Some(func));
                    }
                }
                if let Some(mut func) = this.state.callbacks.active_status_change.take() {
                    func(activated);
                    this.state.callbacks.active_status_change.set(Some(func));
                }
            })
            .detach();

        None
    }

    fn handle_wm_getobject(&self, wparam: WPARAM, lparam: LPARAM) -> Option<isize> {
        let result = {
            let mut a11y = self.state.a11y.borrow_mut();
            let a11y = a11y.as_mut()?;
            a11y.adapter.handle_wm_getobject(
                accesskit_windows::WPARAM(wparam.0),
                accesskit_windows::LPARAM(lparam.0),
                &mut a11y.activation_handler,
            )?
        };
        // The borrow above must be dropped before calling `.into()`, because
        // it calls `UiaReturnRawElementProvider` which may send a nested
        // `WM_GETOBJECT` back into this window procedure.
        let lresult: accesskit_windows::LRESULT = result.into();
        Some(lresult.0)
    }

    fn handle_create_msg(&self, handle: HWND) -> Option<isize> {
        if self.hide_title_bar {
            notify_frame_changed(handle);
            Some(0)
        } else {
            None
        }
    }

    fn handle_dpi_changed_msg(
        &self,
        handle: HWND,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<isize> {
        let new_dpi = wparam.loword() as f32;

        let is_maximized = self.state.is_maximized();
        let new_scale_factor = new_dpi / USER_DEFAULT_SCREEN_DPI as f32;
        self.state.scale_factor.set(new_scale_factor);
        self.state.border_offset.update(handle).log_err();

        self.state
            .direct_manipulation
            .set_scale_factor(new_scale_factor);

        if is_maximized {
            // Get the monitor and its work area at the new DPI
            let monitor = unsafe { MonitorFromWindow(handle, MONITOR_DEFAULTTONEAREST) };
            let mut monitor_info: MONITORINFO = unsafe { std::mem::zeroed() };
            monitor_info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
            if unsafe { GetMonitorInfoW(monitor, &mut monitor_info) }.as_bool() {
                let work_area = monitor_info.rcWork;
                let width = work_area.right - work_area.left;
                let height = work_area.bottom - work_area.top;

                // Update the window size to match the new monitor work area
                // This will trigger WM_SIZE which will handle the size change
                unsafe {
                    SetWindowPos(
                        handle,
                        None,
                        work_area.left,
                        work_area.top,
                        width,
                        height,
                        SWP_NOZORDER | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                    )
                    .context("unable to set maximized window position after dpi has changed")
                    .log_err();
                }

                // SetWindowPos may not send WM_SIZE for maximized windows in some cases,
                // so we manually update the size to ensure proper rendering
                let device_size = size(DevicePixels(width), DevicePixels(height));
                self.handle_size_change(device_size, new_scale_factor, true);
            }
        } else {
            // For non-maximized windows, use the suggested RECT from the system
            let rect = unsafe { &*(lparam.0 as *const RECT) };
            let width = rect.right - rect.left;
            let height = rect.bottom - rect.top;
            // this will emit `WM_SIZE` and `WM_MOVE` right here
            // even before this function returns
            // the new size is handled in `WM_SIZE`
            unsafe {
                SetWindowPos(
                    handle,
                    None,
                    rect.left,
                    rect.top,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                )
                .context("unable to set window position after dpi has changed")
                .log_err();
            }
        }

        Some(0)
    }

    fn handle_display_change_msg(self: &Rc<Self>, handle: HWND) -> Option<isize> {
        let new_monitor = unsafe { MonitorFromWindow(handle, MONITOR_DEFAULTTONULL) };
        if new_monitor.is_invalid() {
            log::error!("No monitor detected!");
            return None;
        }
        let new_display = WindowsDisplay::new(WindowsDisplay::display_id_for_monitor(new_monitor))?;
        self.set_display(new_display);
        self.draw_window(handle, true);
        Some(0)
    }

    // Windows can deliver `WM_DISPLAYCHANGE` and `WM_MOVE` while GPUI is
    // updating a window (e.g. a clipboard read during a draw pumps sent
    // messages), so report the change after that update completes.
    fn set_display(self: &Rc<Self>, display: WindowsDisplay) {
        self.state.display.set(display);
        let this = self.clone();
        self.executor
            .spawn(async move {
                if let Some(mut callback) = this.state.callbacks.display_changed.take() {
                    callback();
                    this.state.callbacks.display_changed.set(Some(callback));
                }
            })
            .detach();
    }

    fn handle_hit_test_msg(&self, handle: HWND, lparam: LPARAM) -> Option<isize> {
        if self.state.is_fullscreen() {
            return None;
        }

        let callback = self.state.callbacks.hit_test_window_control.take();
        let drag_area = if let Some(mut callback) = callback {
            let area = callback();
            self.state
                .callbacks
                .hit_test_window_control
                .set(Some(callback));
            area.and_then(|area| match area {
                WindowControlArea::Drag if self.is_movable => Some(HTCAPTION as _),
                WindowControlArea::Drag => None,
                WindowControlArea::Close => Some(HTCLOSE as _),
                WindowControlArea::Max if self.is_resizable => Some(HTMAXBUTTON as _),
                WindowControlArea::Max if self.is_movable => Some(HTCAPTION as _),
                WindowControlArea::Max => Some(HTNOWHERE as _),
                WindowControlArea::Min if self.is_minimizable => Some(HTMINBUTTON as _),
                WindowControlArea::Min if self.is_movable => Some(HTCAPTION as _),
                WindowControlArea::Min => Some(HTNOWHERE as _),
            })
        } else {
            None
        };

        if !self.hide_title_bar {
            // If the OS draws the title bar, we don't need to handle hit test messages.
            return drag_area;
        }

        let dpi = unsafe { GetDpiForWindow(handle) };
        // Client decorations leave only a one-pixel native resize target on some Windows builds.
        // Resolve every edge against the complete outer rect before considering app titlebar hitboxes.
        let frame_x = get_frame_thicknessx(dpi);
        let frame_y = get_frame_thicknessy(dpi);
        let cursor_point = POINT {
            x: lparam.signed_loword().into(),
            y: lparam.signed_hiword().into(),
        };
        let mut window_rect = RECT::default();
        unsafe { GetWindowRect(handle, &mut window_rect) }.log_err()?;
        if self.is_resizable
            && !self.state.is_maximized()
            && let Some(hit_test) = resize_hit_test(cursor_point, window_rect, frame_x, frame_y)
        {
            return Some(hit_test as isize);
        }

        drag_area
    }

    fn handle_nc_mouse_move_msg(&self, handle: HWND, lparam: LPARAM) -> Option<isize> {
        self.start_tracking_mouse(handle, TME_LEAVE | TME_NONCLIENT);
        self.restore_cursor_after_hide();

        let mut func = self.state.callbacks.input.take()?;
        let scale_factor = self.state.scale_factor.get();

        let mut cursor_point = POINT {
            x: lparam.signed_loword().into(),
            y: lparam.signed_hiword().into(),
        };
        unsafe { ScreenToClient(handle, &mut cursor_point).ok().log_err() };
        let input = PlatformInput::MouseMove(MouseMoveEvent {
            relative_delta: None,
            position: logical_point(cursor_point.x as f32, cursor_point.y as f32, scale_factor),
            pressed_button: None,
            modifiers: current_modifiers(),
        });
        let handled = !func(input).propagate;
        self.state.callbacks.input.set(Some(func));

        if handled { Some(0) } else { None }
    }

    fn handle_nc_mouse_down_msg(
        &self,
        handle: HWND,
        button: MouseButton,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<isize> {
        if let Some(mut func) = self.state.callbacks.input.take() {
            let scale_factor = self.state.scale_factor.get();
            let mut cursor_point = POINT {
                x: lparam.signed_loword().into(),
                y: lparam.signed_hiword().into(),
            };
            unsafe { ScreenToClient(handle, &mut cursor_point).ok().log_err() };
            let physical_point = point(DevicePixels(cursor_point.x), DevicePixels(cursor_point.y));
            let click_count = self.state.click_state.update(button, physical_point);

            let input = PlatformInput::MouseDown(MouseDownEvent {
                button,
                position: logical_point(cursor_point.x as f32, cursor_point.y as f32, scale_factor),
                modifiers: current_modifiers(),
                click_count,
                first_mouse: false,
            });
            let handled = !func(input).propagate;
            self.state.callbacks.input.set(Some(func));

            if handled {
                return Some(0);
            }
        } else {
        };

        // Since these are handled in handle_nc_mouse_up_msg we must prevent the default window proc
        if button == MouseButton::Left {
            match wparam.0 as u32 {
                HTMINBUTTON => self.state.nc_button_pressed.set(Some(HTMINBUTTON)),
                HTMAXBUTTON => self.state.nc_button_pressed.set(Some(HTMAXBUTTON)),
                HTCLOSE => self.state.nc_button_pressed.set(Some(HTCLOSE)),
                _ => return None,
            };
            Some(0)
        } else {
            None
        }
    }

    fn handle_nc_mouse_up_msg(
        &self,
        handle: HWND,
        button: MouseButton,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<isize> {
        if let Some(mut func) = self.state.callbacks.input.take() {
            let scale_factor = self.state.scale_factor.get();

            let mut cursor_point = POINT {
                x: lparam.signed_loword().into(),
                y: lparam.signed_hiword().into(),
            };
            unsafe { ScreenToClient(handle, &mut cursor_point).ok().log_err() };
            let input = PlatformInput::MouseUp(MouseUpEvent {
                button,
                position: logical_point(cursor_point.x as f32, cursor_point.y as f32, scale_factor),
                modifiers: current_modifiers(),
                click_count: 1,
            });
            let handled = !func(input).propagate;
            self.state.callbacks.input.set(Some(func));

            if handled {
                return Some(0);
            }
        } else {
        }

        let last_pressed = self.state.nc_button_pressed.take();
        if button == MouseButton::Left
            && let Some(last_pressed) = last_pressed
        {
            let handled = match (wparam.0 as u32, last_pressed) {
                (HTMINBUTTON, HTMINBUTTON) if self.is_minimizable => {
                    unsafe { ShowWindowAsync(handle, SW_MINIMIZE).ok().log_err() };
                    true
                }
                (HTMINBUTTON, HTMINBUTTON) => true,
                (HTMAXBUTTON, HTMAXBUTTON) if self.is_resizable => {
                    if self.state.is_maximized() {
                        unsafe { ShowWindowAsync(handle, SW_NORMAL).ok().log_err() };
                    } else {
                        unsafe { ShowWindowAsync(handle, SW_MAXIMIZE).ok().log_err() };
                    }
                    true
                }
                (HTMAXBUTTON, HTMAXBUTTON) => true,
                (HTCLOSE, HTCLOSE) => {
                    unsafe {
                        PostMessageW(Some(handle), WM_CLOSE, WPARAM::default(), LPARAM::default())
                            .log_err()
                    };
                    true
                }
                _ => false,
            };
            if handled {
                return Some(0);
            }
        }

        None
    }

    fn handle_cursor_changed(&self, lparam: LPARAM) -> Option<isize> {
        let current_cursor = if lparam.0 == 0 {
            None
        } else {
            Some(HCURSOR(lparam.0 as _))
        };
        self.state.current_cursor.set(current_cursor);

        if self.state.hovered.get() {
            // WM_SETCURSOR precedes WM_MOUSEMOVE, so waiting for another pointer event leaves the
            // previous visible handle active after an I-beam-to-arrow transition.
            let visible_cursor = if self.state.cursor_visible.load(Ordering::Relaxed) {
                current_cursor
            } else {
                None
            };
            unsafe { SetCursor(visible_cursor) };
        }

        Some(0)
    }

    fn handle_set_cursor(&self, handle: HWND, lparam: LPARAM) -> Option<isize> {
        if unsafe { !IsWindowEnabled(handle).as_bool() }
            || matches!(
                lparam.loword() as u32,
                HTLEFT
                    | HTRIGHT
                    | HTTOP
                    | HTTOPLEFT
                    | HTTOPRIGHT
                    | HTBOTTOM
                    | HTBOTTOMLEFT
                    | HTBOTTOMRIGHT
            )
        {
            return None;
        }
        let cursor = if !self.state.relative_mouse_active.get()
            && self.state.cursor_visible.load(Ordering::Relaxed)
        {
            self.state.current_cursor.get()
        } else {
            None
        };
        unsafe {
            SetCursor(cursor);
        };
        Some(1)
    }

    fn handle_system_settings_changed(
        &self,
        handle: HWND,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<isize> {
        if wparam.0 != 0 {
            self.state.click_state.system_update(wparam.0);
            self.state.border_offset.update(handle).log_err();
            // system settings may emit a window message which wants to take the refcell self.state, so drop it

            self.system_settings().update(wparam.0);
        } else {
            self.handle_system_theme_changed(handle, lparam)?;
        };

        Some(0)
    }

    fn handle_system_theme_changed(&self, handle: HWND, lparam: LPARAM) -> Option<isize> {
        // lParam is a pointer to a string that indicates the area containing the system parameter
        // that was changed.
        let parameter = PCWSTR::from_raw(lparam.0 as _);
        if unsafe { !parameter.is_null() && !parameter.is_empty() }
            && let Some(parameter_string) = unsafe { parameter.to_string() }.log_err()
        {
            log::info!("System settings changed: {}", parameter_string);
            if parameter_string.as_str() == "ImmersiveColorSet" {
                let new_appearance = system_appearance()
                    .context("unable to get system appearance when handling ImmersiveColorSet")
                    .log_err()?;

                if new_appearance != self.state.appearance.get() {
                    self.state.appearance.set(new_appearance);
                    let mut callback = self.state.callbacks.appearance_changed.take()?;

                    callback();
                    self.state.callbacks.appearance_changed.set(Some(callback));
                    configure_dwm_dark_mode(handle, new_appearance);
                }
            }
        }
        Some(0)
    }

    fn handle_input_language_changed(&self) -> Option<isize> {
        unsafe {
            PostMessageW(
                Some(self.platform_window_handle),
                WM_GPUI_KEYBOARD_LAYOUT_CHANGED,
                WPARAM(self.validation_number),
                LPARAM(0),
            )
            .log_err();
        }
        Some(0)
    }

    fn handle_window_visibility_changed(
        self: &Rc<Self>,
        handle: HWND,
        wparam: WPARAM,
    ) -> Option<isize> {
        self.report_visibility();
        if wparam.0 == 1 {
            self.draw_window(handle, false);
        }
        None
    }

    /// The vsync thread saw the window become presentable or stop being so.
    /// Cloaking, e.g. switching virtual desktops, sends the window no message
    /// of its own.
    fn handle_presentability_changed(self: &Rc<Self>, wparam: WPARAM) -> Option<isize> {
        if wparam.0 != self.validation_number {
            return None;
        }
        self.report_visibility();
        Some(0)
    }

    // The window procedure can run while GPUI is updating this window (e.g.
    // `ShowWindow` from an action handler), so deliver observers after that
    // update completes, as activation does. The state is read at delivery so
    // a burst of messages collapses to the final value.
    fn report_visibility(self: &Rc<Self>) {
        if self.state.last_visibility.get().is_none() {
            return;
        }
        let this = self.clone();
        self.executor
            .spawn(async move {
                let visibility = this.visibility();
                if this.state.last_visibility.get() == Some(visibility) {
                    return;
                }
                this.state.last_visibility.set(Some(visibility));
                if let Some(mut callback) = this.state.callbacks.visibility_change.take() {
                    callback(visibility);
                    this.state.callbacks.visibility_change.set(Some(callback));
                }
            })
            .detach();
    }

    fn handle_gpui_events(
        &self,
        handle: HWND,
        message: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> Option<isize> {
        if wparam.0 != self.validation_number {
            return None;
        }
        match message {
            WM_GPUI_CURSOR_STYLE_CHANGED => self.handle_cursor_changed(lparam),
            WM_GPUI_FORCE_UPDATE_WINDOW => self.draw_window(handle, true),
            #[cfg(feature = "d3d11")]
            WM_GPUI_GPU_DEVICE_LOST => self.handle_device_lost(lparam),
            _ => unreachable!(),
        }
    }

    #[cfg(feature = "d3d11")]
    fn handle_device_lost(&self, lparam: LPARAM) -> Option<isize> {
        if lparam.0 == 0 {
            return None;
        }
        // SendMessageW only lends the devices for this callback. Rebuild during a
        // coordinated draw so a nested window message cannot reborrow the renderer.
        let devices = unsafe { &*(lparam.0 as *const GraphicsSession) };
        self.state.pending_renderer_recovery.replace(Some(
            crate::window::PendingRendererRecovery {
                devices: devices.clone(),
                retry_at: None,
            },
        ));
        self.state.force_render_pending.set(true);
        Some(0)
    }

    fn handle_dm_pointer_hit_test(&self, wparam: WPARAM) -> Option<isize> {
        self.state.direct_manipulation.on_pointer_hit_test(wparam);
        None
    }

    #[inline]
    fn draw_window(&self, handle: HWND, force_render: bool) -> Option<isize> {
        let Some(_guard) = self.state.draw_coordinator.try_begin_draw() else {
            log::debug!("deferring re-entrant draw of window {handle:?}");
            if force_render {
                self.state.force_render_pending.set(true);
            }
            // Validate the region so a nested message pump doesn't keep
            // re-dispatching WM_PAINT for the still-invalid region in a busy
            // loop until the in-progress draw unwinds.
            unsafe { ValidateRect(Some(handle), None).ok().log_err() };
            self.request_vsync_frame();
            return Some(0);
        };
        // A new invalidation during the frame must survive until the next WM_PAINT.
        unsafe { ValidateRect(Some(handle), None).ok().log_err() };
        if !self.visibility().is_visible() {
            self.state
                .force_render_pending
                .set(force_render || self.state.force_render_pending.get());
            self.request_vsync_frame();
            return Some(0);
        }
        let pending = self.state.pending_renderer_recovery.take();
        if let Some(mut pending) = pending {
            let now = std::time::Instant::now();
            if pending.retry_at.is_none_or(|at| now >= at) {
                match pending
                    .devices
                    .recover_renderer(&mut self.state.renderer.borrow_mut())
                {
                    Ok(()) => {
                        pending.retry_at = None;
                        self.state.force_render_pending.set(true);
                    }
                    Err(err) => {
                        if pending.retry_at.is_none() {
                            log::error!("Window renderer recovery failed; retrying: {err:#}");
                        }
                        pending.retry_at =
                            Some(std::time::Instant::now() + std::time::Duration::from_secs(1));
                    }
                }
            }
            if pending.retry_at.is_some() {
                self.state
                    .pending_renderer_recovery
                    .borrow_mut()
                    .get_or_insert(pending);
                self.request_vsync_frame();
                return Some(0);
            }
        }
        let mut request_frame = self.state.callbacks.request_frame.take()?;
        self.state.direct_manipulation.update();
        if self.state.direct_manipulation.needs_updates() {
            self.request_vsync_frame();
        }

        let events = self.state.direct_manipulation.drain_events();
        if !events.is_empty() {
            if let Some(mut func) = self.state.callbacks.input.take() {
                for event in events {
                    func(event);
                }
                self.state.callbacks.input.set(Some(func));
            }
        }

        let force_render = force_render || self.state.force_render_pending.take();
        {
            if force_render {
                // Re-enable drawing after a device loss recovery. The forced render
                // will rebuild the scene with fresh atlas textures.
                self.state.renderer.borrow_mut().mark_drawable();
            }
        }
        let (signal_at, signal_source) = self.state.frame_signal.take().map_or(
            (None, FrameRequestSource::NativeCallback),
            |(at, source)| (Some(at), source),
        );
        request_frame(RequestFrameOptions {
            require_presentation: false,
            force_render,
            signal_at,
            signal_source,
        });

        self.state.callbacks.request_frame.set(Some(request_frame));
        self.update_ime_enabled(handle);

        Some(0)
    }

    #[inline]
    fn parse_char_message(&self, wparam: WPARAM) -> Option<String> {
        let code_point = wparam.loword();

        // https://www.unicode.org/versions/Unicode16.0.0/core-spec/chapter-3/#G2630
        match code_point {
            0xD800..=0xDBFF => {
                // High surrogate, wait for low surrogate
                self.state.pending_surrogate.set(Some(code_point));
                None
            }
            0xDC00..=0xDFFF => {
                if let Some(high_surrogate) = self.state.pending_surrogate.take() {
                    // Low surrogate, combine with pending high surrogate
                    String::from_utf16(&[high_surrogate, code_point]).ok()
                } else {
                    // Invalid low surrogate without a preceding high surrogate
                    log::warn!(
                        "Received low surrogate without a preceding high surrogate: {code_point:x}"
                    );
                    None
                }
            }
            _ => {
                self.state.pending_surrogate.set(None);
                char::from_u32(code_point as u32)
                    .filter(|c| !c.is_control())
                    .map(|c| c.to_string())
            }
        }
    }

    /// Clear the hidden flag and restore the cursor immediately
    fn restore_cursor_after_hide(&self) {
        if !self.state.cursor_visible.swap(true, Ordering::Relaxed) {
            unsafe {
                SetCursor(self.state.current_cursor.get());
            }
        }
    }

    fn start_tracking_mouse(&self, handle: HWND, flags: TRACKMOUSEEVENT_FLAGS) {
        if !self.state.hovered.get() {
            self.state.hovered.set(true);
            unsafe {
                TrackMouseEvent(&mut TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: flags,
                    hwndTrack: handle,
                    dwHoverTime: HOVER_DEFAULT,
                })
                .log_err()
            };
            if let Some(mut callback) = self.state.callbacks.hovered_status_change.take() {
                callback(true);
                self.state
                    .callbacks
                    .hovered_status_change
                    .set(Some(callback));
            }
        }
    }

    fn with_input_handler<F, R>(&self, f: F) -> Option<R>
    where
        F: FnOnce(&mut PlatformInputHandler) -> R,
    {
        let mut input_handler = self.state.input_handler.take()?;
        let result = f(&mut input_handler);
        self.state.input_handler.set(Some(input_handler));
        Some(result)
    }

    fn with_input_handler_and_scale_factor<F, R>(&self, f: F) -> Option<R>
    where
        F: FnOnce(&mut PlatformInputHandler, f32) -> Option<R>,
    {
        let mut input_handler = self.state.input_handler.take()?;
        let scale_factor = self.state.scale_factor.get();

        let result = f(&mut input_handler, scale_factor);
        self.state.input_handler.set(Some(input_handler));
        result
    }
}

struct ImeContext {
    hwnd: HWND,
    himc: HIMC,
}

impl ImeContext {
    fn get(hwnd: HWND) -> Option<Self> {
        let himc = unsafe { ImmGetContext(hwnd) };
        if himc.is_invalid() {
            return None;
        }
        Some(Self { hwnd, himc })
    }
}

impl std::ops::Deref for ImeContext {
    type Target = HIMC;
    fn deref(&self) -> &HIMC {
        &self.himc
    }
}

impl Drop for ImeContext {
    fn drop(&mut self) {
        unsafe {
            ImmReleaseContext(self.hwnd, self.himc).ok().log_err();
        }
    }
}

fn native_key(w: WPARAM, l: LPARAM) -> gpui::NativeKey {
    let vk = w.loword();
    let scan = l.hiword() & 0xff;
    let extended = l.hiword() & 0x100 != 0;
    let name = match (VIRTUAL_KEY(vk), extended) {
        (VK_SHIFT, _) => Some(if scan == 54 { "shift_r" } else { "shift_l" }),
        (VK_CONTROL, _) => Some(if extended { "control_r" } else { "control_l" }),
        (VK_MENU | VK_LMENU | VK_RMENU, _) => Some(if extended || vk == VK_RMENU.0 {
            "alt_r"
        } else {
            "alt_l"
        }),
        (VK_LWIN, _) => Some("super_l"),
        (VK_RWIN, _) => Some("super_r"),
        (VK_CAPITAL, _) => Some("capslock"),
        (VK_RETURN, true) => Some("kp_enter"),
        (VK_INSERT, false) => Some("kp_insert"),
        (VK_DELETE, false) => Some("kp_delete"),
        (VK_UP, false) => Some("kp_up"),
        (VK_DOWN, false) => Some("kp_down"),
        (VK_LEFT, false) => Some("kp_left"),
        (VK_RIGHT, false) => Some("kp_right"),
        (VK_PRIOR, false) => Some("kp_pageup"),
        (VK_NEXT, false) => Some("kp_pagedown"),
        (VK_HOME, false) => Some("kp_home"),
        (VK_END, false) => Some("kp_end"),
        (VK_CLEAR, _) => Some("kp_begin"),
        (VK_DIVIDE, _) => Some("kp_divide"),
        (VK_MULTIPLY, _) => Some("kp_multiply"),
        (VK_DECIMAL, _) => Some("kp_decimal"),
        (VK_ADD, _) => Some("kp_add"),
        (VK_SUBTRACT, _) => Some("kp_subtract"),
        (VK_SEPARATOR, _) => Some("kp_separator"),
        _ if (0x60..=0x69).contains(&vk) => Some(
            [
                "kp_0", "kp_1", "kp_2", "kp_3", "kp_4", "kp_5", "kp_6", "kp_7", "kp_8", "kp_9",
            ][(vk - 0x60) as usize],
        ),
        _ => None,
    };
    gpui::NativeKey {
        physical: if scan == 0 {
            0x10000 + u32::from(vk)
        } else {
            u32::from(l.hiword() & 0x1ff)
        },
        base: if extended {
            None
        } else {
            gpui::NativeKey::pc_base(scan)
        },
        windows: Some(gpui::WindowsKey {
            virtual_key: vk,
            scan,
            state: u16::from(extended) << 8,
            repeat: (l.0 as u16).max(1),
        }),
        name,
        ..Default::default()
    }
}

fn native_state(native: &mut gpui::NativeKey, keys: &[u8; 256]) {
    let down = |v: VIRTUAL_KEY| keys[v.0 as usize] & 128 != 0;
    native.shift = down(VK_SHIFT);
    native.caps_lock = keys[VK_CAPITAL.0 as usize] & 1 != 0;
    native.num_lock = keys[VK_NUMLOCK.0 as usize] & 1 != 0;
    if let Some(info) = &mut native.windows {
        for (i, v) in [VK_RMENU, VK_LMENU, VK_RCONTROL, VK_LCONTROL, VK_SHIFT]
            .into_iter()
            .enumerate()
        {
            info.state |= u16::from(down(v)) << i;
        }
        info.state |= (u16::from(native.num_lock) << 5)
            | (u16::from(keys[VK_SCROLL.0 as usize] & 1) << 6)
            | (u16::from(native.caps_lock) << 7);
    }
}

fn handle_key_event<F>(
    wparam: WPARAM,
    lparam: LPARAM,
    state: &WindowsWindowState,
    native: &mut gpui::NativeKey,
    f: F,
) -> Option<PlatformInput>
where
    F: FnOnce(Keystroke, bool) -> PlatformInput,
{
    let virtual_key = VIRTUAL_KEY(wparam.loword());
    let modifiers = current_modifiers();

    if matches!(
        virtual_key,
        VK_SHIFT | VK_CONTROL | VK_MENU | VK_LMENU | VK_RMENU | VK_LWIN | VK_RWIN | VK_CAPITAL
    ) && let Some(key) = native.name
        && let Some(mut send) = state.callbacks.input.take()
    {
        let mut keys = [0u8; 256];
        if unsafe { GetKeyboardState(&mut keys) }.is_ok() {
            native_state(native, &keys);
        }
        let pressed = lparam.hiword() & 0x8000 == 0;
        native.dispatch(|| {
            send(PlatformInput::PhysicalModifier(
                gpui::PhysicalModifierEvent {
                    key,
                    modifiers,
                    pressed,
                },
            ))
        });
        state.callbacks.input.set(Some(send));
    }
    match virtual_key {
        VK_SHIFT | VK_CONTROL | VK_MENU | VK_LMENU | VK_RMENU | VK_LWIN | VK_RWIN => {
            if state
                .last_reported_modifiers
                .get()
                .is_some_and(|prev_modifiers| prev_modifiers == modifiers)
            {
                return None;
            }
            state.last_reported_modifiers.set(Some(modifiers));
            Some(PlatformInput::ModifiersChanged(ModifiersChangedEvent {
                modifiers,
                capslock: current_capslock(),
            }))
        }
        VK_PACKET => None,
        VK_CAPITAL => {
            let capslock = current_capslock();
            if state
                .last_reported_capslock
                .get()
                .is_some_and(|prev_capslock| prev_capslock == capslock)
            {
                return None;
            }
            state.last_reported_capslock.set(Some(capslock));
            Some(PlatformInput::ModifiersChanged(ModifiersChangedEvent {
                modifiers,
                capslock,
            }))
        }
        vkey => {
            let keystroke = parse_normal_key(vkey, lparam, modifiers, native)?;
            Some(f(keystroke.0, keystroke.1))
        }
    }
}

fn parse_immutable(vkey: VIRTUAL_KEY) -> Option<String> {
    Some(
        match vkey {
            VK_SPACE => "space",
            VK_BACK => "backspace",
            VK_RETURN => "enter",
            VK_TAB => "tab",
            VK_UP => "up",
            VK_DOWN => "down",
            VK_RIGHT => "right",
            VK_LEFT => "left",
            VK_HOME => "home",
            VK_END => "end",
            VK_PRIOR => "pageup",
            VK_NEXT => "pagedown",
            VK_BROWSER_BACK => "back",
            VK_BROWSER_FORWARD => "forward",
            VK_ESCAPE => "escape",
            VK_INSERT => "insert",
            VK_DELETE => "delete",
            VK_APPS => "menu",
            VK_SNAPSHOT => "printscreen",
            VK_NUMLOCK => "numlock",
            VK_SCROLL => "scrolllock",
            VK_PAUSE => "pause",
            VK_VOLUME_UP => "volumeup",
            VK_VOLUME_DOWN => "volumedown",
            VK_VOLUME_MUTE => "mute",
            VK_MEDIA_NEXT_TRACK => "medianext",
            VK_MEDIA_PREV_TRACK => "mediaprevious",
            VK_MEDIA_PLAY_PAUSE => "mediaplaypause",
            VK_MEDIA_STOP => "mediastop",
            VK_F1 => "f1",
            VK_F2 => "f2",
            VK_F3 => "f3",
            VK_F4 => "f4",
            VK_F5 => "f5",
            VK_F6 => "f6",
            VK_F7 => "f7",
            VK_F8 => "f8",
            VK_F9 => "f9",
            VK_F10 => "f10",
            VK_F11 => "f11",
            VK_F12 => "f12",
            VK_F13 => "f13",
            VK_F14 => "f14",
            VK_F15 => "f15",
            VK_F16 => "f16",
            VK_F17 => "f17",
            VK_F18 => "f18",
            VK_F19 => "f19",
            VK_F20 => "f20",
            VK_F21 => "f21",
            VK_F22 => "f22",
            VK_F23 => "f23",
            VK_F24 => "f24",
            _ => return None,
        }
        .to_string(),
    )
}

fn parse_normal_key(
    vkey: VIRTUAL_KEY,
    lparam: LPARAM,
    mut modifiers: Modifiers,
    native: &mut gpui::NativeKey,
) -> Option<(Keystroke, bool)> {
    let (key_char, prefer_character_input) = process_key(vkey, lparam.hiword(), native);

    let key = parse_immutable(vkey)
        .or_else(|| {
            let scan_code = lparam.hiword() & 0xFF;
            get_keystroke_key(vkey, scan_code as u32, &mut modifiers)
        })
        .or_else(|| native.name.map(str::to_owned))?;

    Some((
        Keystroke {
            modifiers,
            key,
            key_char,
        },
        prefer_character_input,
    ))
}

fn process_key(
    vkey: VIRTUAL_KEY,
    scan_code: u16,
    native: &mut gpui::NativeKey,
) -> (Option<String>, bool) {
    let mut keyboard_state = [0u8; 256];
    unsafe {
        if GetKeyboardState(&mut keyboard_state).is_err() {
            return (None, false);
        }
    }

    native_state(native, &keyboard_state);
    if native.shift && native.base.is_some() {
        let raw = unsafe { MapVirtualKeyW(vkey.0.into(), MAPVK_VK_TO_CHAR) };
        native.unshifted = char::from_u32(raw & 0xffff)
            .filter(|c| !c.is_control())
            .map(|c| c.to_ascii_lowercase());
    }
    let mut buffer_c = [0u16; 8];
    let result_c = unsafe {
        ToUnicode(
            vkey.0 as u32,
            scan_code as u32,
            Some(&keyboard_state),
            &mut buffer_c,
            0x4,
        )
    };

    if result_c == 0 {
        return (None, false);
    }

    let c = &buffer_c[..result_c.unsigned_abs() as usize];
    let key_char = String::from_utf16(c)
        .ok()
        .filter(|s| !s.is_empty() && !s.chars().next().unwrap().is_control());

    if result_c < 0 {
        return (key_char, true);
    }

    if key_char.is_none() {
        return (None, false);
    }

    // Workaround for some bug that makes the compiler think keyboard_state is still zeroed out
    let keyboard_state = std::hint::black_box(keyboard_state);
    let ctrl_down = (keyboard_state[VK_CONTROL.0 as usize] & 0x80) != 0;
    let alt_down = (keyboard_state[VK_MENU.0 as usize] & 0x80) != 0;
    let win_down = (keyboard_state[VK_LWIN.0 as usize] & 0x80) != 0
        || (keyboard_state[VK_RWIN.0 as usize] & 0x80) != 0;

    let has_modifiers = ctrl_down || alt_down || win_down;
    if !has_modifiers {
        return (key_char, false);
    }

    let mut state_no_modifiers = keyboard_state;
    state_no_modifiers[VK_CONTROL.0 as usize] = 0;
    state_no_modifiers[VK_LCONTROL.0 as usize] = 0;
    state_no_modifiers[VK_RCONTROL.0 as usize] = 0;
    state_no_modifiers[VK_MENU.0 as usize] = 0;
    state_no_modifiers[VK_LMENU.0 as usize] = 0;
    state_no_modifiers[VK_RMENU.0 as usize] = 0;
    state_no_modifiers[VK_LWIN.0 as usize] = 0;
    state_no_modifiers[VK_RWIN.0 as usize] = 0;

    let mut buffer_c_no_modifiers = [0u16; 8];
    let result_c_no_modifiers = unsafe {
        ToUnicode(
            vkey.0 as u32,
            scan_code as u32,
            Some(&state_no_modifiers),
            &mut buffer_c_no_modifiers,
            0x4,
        )
    };

    let c_no_modifiers = &buffer_c_no_modifiers[..result_c_no_modifiers.unsigned_abs() as usize];
    (
        key_char,
        result_c != result_c_no_modifiers || c != c_no_modifiers,
    )
}

fn parse_ime_composition_string(ctx: HIMC, comp_type: IME_COMPOSITION_STRING) -> Option<Vec<u16>> {
    let bytes = read_ime_composition(ctx, comp_type)?;
    Some(utf16_from_bytes(&bytes))
}

fn read_ime_composition(ctx: HIMC, comp_type: IME_COMPOSITION_STRING) -> Option<Vec<u8>> {
    read_sized(|buffer| {
        let (ptr, len) = match buffer {
            Some(buffer) => (Some(buffer.as_mut_ptr().cast()), buffer.len() as u32),
            None => (None, 0),
        };
        // SAFETY: `ptr` is either null with a length of 0, or points to `len` writable bytes
        // that outlive the call.
        unsafe { ImmGetCompositionStringW(ctx, comp_type, ptr, len) }
    })
}

/// Asks `read` for a size in bytes, then calls it again with a buffer of that size.
///
/// `read` returns what `ImmGetCompositionStringW` does: a number of bytes, or a negative
/// `IMM_ERROR_*` code, for which this returns `None`.
fn read_sized(mut read: impl FnMut(Option<&mut [u8]>) -> i32) -> Option<Vec<u8>> {
    let size = usize::try_from(read(None)).ok()?;
    let mut bytes = vec![0; size];
    if size > 0 {
        let written = usize::try_from(read(Some(&mut bytes))).ok()?;
        if written > size {
            return None;
        }
        bytes.truncate(written);
    }
    Some(bytes)
}

fn utf16_from_bytes(bytes: &[u8]) -> Vec<u16> {
    let (units, _) = bytes.as_chunks();
    units.iter().copied().map(u16::from_ne_bytes).collect()
}

#[inline]
fn retrieve_composition_cursor_position(ctx: HIMC) -> Option<usize> {
    usize::try_from(unsafe { ImmGetCompositionStringW(ctx, GCS_CURSORPOS, None, 0) }).ok()
}

fn should_use_ime_cursor_position(ctx: HIMC, cursor_pos: usize) -> bool {
    let Some(attrs) = read_ime_composition(ctx, GCS_COMPATTR) else {
        return false;
    };

    // Keep the cursor adjacent to the inserted text by only using the suggested position
    // if it's adjacent to unconverted text.
    let at_cursor_is_input = cursor_pos < attrs.len() && attrs[cursor_pos] == (ATTR_INPUT as u8);
    let before_cursor_is_input = cursor_pos > 0
        && (cursor_pos - 1) < attrs.len()
        && attrs[cursor_pos - 1] == (ATTR_INPUT as u8);

    at_cursor_is_input || before_cursor_is_input
}

#[inline]
fn is_virtual_key_pressed(vkey: VIRTUAL_KEY) -> bool {
    unsafe { GetKeyState(vkey.0 as i32) < 0 }
}

#[inline]
pub(crate) fn current_modifiers() -> Modifiers {
    Modifiers {
        control: is_virtual_key_pressed(VK_CONTROL),
        alt: is_virtual_key_pressed(VK_MENU),
        shift: is_virtual_key_pressed(VK_SHIFT),
        platform: is_virtual_key_pressed(VK_LWIN) || is_virtual_key_pressed(VK_RWIN),
        function: false,
    }
}

#[inline]
pub(crate) fn current_capslock() -> Capslock {
    let on = unsafe { GetKeyState(VK_CAPITAL.0 as i32) & 1 } > 0;
    Capslock { on }
}

// there is some additional non-visible space when talking about window
// borders on Windows:
// - SM_CXSIZEFRAME: The resize handle.
// - SM_CXPADDEDBORDER: Additional border space that isn't part of the resize handle.
fn get_frame_thicknessx(dpi: u32) -> i32 {
    let resize_frame_thickness = unsafe { GetSystemMetricsForDpi(SM_CXSIZEFRAME, dpi) };
    let padding_thickness = unsafe { GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) };
    resize_frame_thickness + padding_thickness
}

fn get_frame_thicknessy(dpi: u32) -> i32 {
    let resize_frame_thickness = unsafe { GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) };
    let padding_thickness = unsafe { GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi) };
    resize_frame_thickness + padding_thickness
}

fn resize_hit_test(cursor: POINT, window: RECT, frame_x: i32, frame_y: i32) -> Option<u32> {
    if cursor.x < window.left
        || cursor.x >= window.right
        || cursor.y < window.top
        || cursor.y >= window.bottom
    {
        return None;
    }

    let left = cursor.x - window.left < frame_x;
    let right = window.right - cursor.x <= frame_x;
    let top = cursor.y - window.top < frame_y;
    let bottom = window.bottom - cursor.y <= frame_y;
    match (left, right, top, bottom) {
        (true, _, true, _) => Some(HTTOPLEFT),
        (_, true, true, _) => Some(HTTOPRIGHT),
        (true, _, _, true) => Some(HTBOTTOMLEFT),
        (_, true, _, true) => Some(HTBOTTOMRIGHT),
        (_, _, true, _) => Some(HTTOP),
        (_, _, _, true) => Some(HTBOTTOM),
        (true, _, _, _) => Some(HTLEFT),
        (_, true, _, _) => Some(HTRIGHT),
        _ => None,
    }
}

fn notify_frame_changed(handle: HWND) {
    unsafe {
        SetWindowPos(
            handle,
            None,
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED
                | SWP_NOACTIVATE
                | SWP_NOCOPYBITS
                | SWP_NOMOVE
                | SWP_NOOWNERZORDER
                | SWP_NOREPOSITION
                | SWP_NOSENDCHANGING
                | SWP_NOSIZE
                | SWP_NOZORDER,
        )
        .log_err();
    }
}

#[cfg(test)]
mod tests {
    use super::{read_sized, resize_hit_test, utf16_from_bytes};

    #[test]
    fn ime_rejects_errors_and_decodes_only_returned_bytes() {
        for error in [-1, -2] {
            assert_eq!(read_sized(|_| error), None);
            assert_eq!(
                read_sized(|buffer| if buffer.is_some() { error } else { 4 }),
                None
            );
        }
        assert_eq!(read_sized(|_| 0), Some(Vec::new()));
        let bytes = read_sized(|buffer| {
            let Some(buffer) = buffer else { return 6 };
            buffer[..2].copy_from_slice(&[0x4c, 0x75]);
            2
        })
        .unwrap();
        assert_eq!(utf16_from_bytes(&bytes), [0x754c]);
    }
    use windows::Win32::{
        Foundation::{POINT, RECT},
        UI::WindowsAndMessaging::{
            HTBOTTOM, HTBOTTOMLEFT, HTBOTTOMRIGHT, HTLEFT, HTRIGHT, HTTOP, HTTOPLEFT, HTTOPRIGHT,
        },
    };

    const WINDOW_RECT: RECT = RECT {
        left: 100,
        top: 200,
        right: 900,
        bottom: 800,
    };

    #[test]
    fn page_wheel_preserves_detents_until_the_viewport_is_known() {
        use gpui::{point, px, size};
        let pixels = |ticks, amount, horizontal| {
            super::wheel_delta(ticks, amount, horizontal)
                .pixel_delta_for_viewport(px(20.), size(px(310.), px(107.)))
        };
        assert_eq!(pixels(-1., u32::MAX, false), point(px(0.), px(-80.)));
        assert_eq!(pixels(0.5, u32::MAX, true), point(px(140.), px(0.)));
        assert_eq!(pixels(0.5, 3, false), point(px(0.), px(30.)));
        assert_eq!(pixels(1., 0, false), point(px(0.), px(0.)));
    }

    #[test]
    fn windows_message_frame_requests_yield_during_draw() {
        use super::{
            Cell, DrawCoordinator, HWND, MSG, PM_NOREMOVE, PM_REMOVE, PeekMessageW,
            WM_GPUI_REQUEST_FRAME,
        };
        let coordinator = DrawCoordinator::new();
        let pending = Cell::new(false);
        let mut message = MSG::default();
        // A null HWND posts to this test thread's private message queue.
        let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
        let mut take_frame = || unsafe {
            PeekMessageW(
                &mut message,
                None,
                WM_GPUI_REQUEST_FRAME,
                WM_GPUI_REQUEST_FRAME,
                PM_REMOVE,
            )
            .as_bool()
        };
        coordinator
            .request_frame(HWND::default(), &pending)
            .unwrap();
        coordinator
            .request_frame(HWND::default(), &pending)
            .unwrap();
        assert!(take_frame());
        assert!(!take_frame());

        pending.set(false);
        let draw = coordinator.try_begin_draw().unwrap();
        for _ in 0..1000 {
            coordinator
                .request_frame(HWND::default(), &pending)
                .unwrap();
        }
        assert!(!take_frame());
        drop(draw);

        // A later external wakeup must still work; only in-draw continuation is deferred.
        coordinator
            .request_frame(HWND::default(), &pending)
            .unwrap();
        assert!(take_frame());
    }

    #[test]
    fn resize_hit_test_covers_edges_and_corners() {
        let cases = [
            (POINT { x: 100, y: 200 }, HTTOPLEFT),
            (POINT { x: 899, y: 200 }, HTTOPRIGHT),
            (POINT { x: 899, y: 799 }, HTBOTTOMRIGHT),
            (POINT { x: 100, y: 799 }, HTBOTTOMLEFT),
            (POINT { x: 500, y: 200 }, HTTOP),
            (POINT { x: 500, y: 799 }, HTBOTTOM),
            (POINT { x: 100, y: 500 }, HTLEFT),
            (POINT { x: 899, y: 500 }, HTRIGHT),
        ];

        for (cursor, expected) in cases {
            assert_eq!(resize_hit_test(cursor, WINDOW_RECT, 8, 8), Some(expected));
        }
        assert_eq!(
            resize_hit_test(POINT { x: 500, y: 500 }, WINDOW_RECT, 8, 8),
            None
        );
    }
}
