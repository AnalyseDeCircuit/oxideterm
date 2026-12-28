use gpui::Window;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScreenCaptureProtectionSupport {
    Supported,
    Unsupported { reason: &'static str },
}

/// Reports whether the current platform exposes a native window capture-exclusion API.
pub fn is_screen_capture_protection_supported() -> bool {
    cfg!(any(target_os = "macos", target_os = "windows"))
}

/// Enables or disables OS-level screen-capture exclusion for a native window.
pub fn apply_screen_capture_protection(
    window: &mut Window,
    protected: bool,
) -> ScreenCaptureProtectionSupport {
    imp::apply_screen_capture_protection(window, protected)
}

#[cfg(target_os = "macos")]
mod imp {
    use objc2_app_kit::{NSView, NSWindowSharingType};
    use raw_window_handle::RawWindowHandle;

    use super::*;

    pub(super) fn apply_screen_capture_protection(
        window: &mut Window,
        protected: bool,
    ) -> ScreenCaptureProtectionSupport {
        let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window) else {
            return ScreenCaptureProtectionSupport::Unsupported {
                reason: "window handle is unavailable",
            };
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return ScreenCaptureProtectionSupport::Unsupported {
                reason: "window is not an AppKit window",
            };
        };
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        let Some(native_window) = view.window() else {
            return ScreenCaptureProtectionSupport::Unsupported {
                reason: "AppKit view is not attached to a window",
            };
        };
        // NSWindowSharingNone excludes the window from ScreenCaptureKit / CGWindowList
        // capture while keeping it visible on the user's own display.
        let sharing = if protected {
            NSWindowSharingType::None
        } else {
            NSWindowSharingType::ReadOnly
        };
        native_window.setSharingType(sharing);
        ScreenCaptureProtectionSupport::Supported
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use raw_window_handle::RawWindowHandle;
    use windows::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE},
    };

    use super::*;

    pub(super) fn apply_screen_capture_protection(
        window: &mut Window,
        protected: bool,
    ) -> ScreenCaptureProtectionSupport {
        let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window) else {
            return ScreenCaptureProtectionSupport::Unsupported {
                reason: "window handle is unavailable",
            };
        };
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return ScreenCaptureProtectionSupport::Unsupported {
                reason: "window is not a Win32 window",
            };
        };
        let hwnd = HWND(handle.hwnd.get() as *mut _);
        let affinity = if protected {
            WDA_EXCLUDEFROMCAPTURE
        } else {
            WDA_NONE
        };
        unsafe {
            if SetWindowDisplayAffinity(hwnd, affinity).is_err() {
                return ScreenCaptureProtectionSupport::Unsupported {
                    reason: "Win32 display affinity is unavailable",
                };
            }
        }
        ScreenCaptureProtectionSupport::Supported
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod imp {
    use super::*;

    pub(super) fn apply_screen_capture_protection(
        _window: &mut Window,
        _protected: bool,
    ) -> ScreenCaptureProtectionSupport {
        ScreenCaptureProtectionSupport::Unsupported {
            reason: "OS-level screen capture protection is unsupported on this platform",
        }
    }
}
