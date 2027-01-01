use gpui::{Window, WindowBackgroundAppearance};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeVibrancyMode {
    Off,
    System,
    Mica,
    Acrylic,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[allow(dead_code)]
pub enum VibrancySupport {
    Supported,
    Transparent,
    Fallback { reason: &'static str },
    Unsupported { reason: &'static str },
}

pub const STANDARD_NATIVE_BLUR_RADIUS: f32 = 20.0;

pub fn available_modes() -> &'static [NativeVibrancyMode] {
    imp::AVAILABLE_MODES
}

/// GPUI handles Wayland blur protocols, but on X11 it only enables the alpha surface.
/// Keep the round trips off the UI thread and cancel stale requests with the window.
#[cfg(target_os = "linux")]
pub fn request_x11_backdrop(
    window: &Window,
    cx: &gpui::App,
    mode: NativeVibrancyMode,
    blur_radius: f32,
    unavailable: impl FnOnce(&mut gpui::App) + 'static,
) -> Option<gpui::Task<()>> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use x11rb::{
        connection::Connection,
        protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode},
        wrapper::ConnectionExt as _,
    };

    let RawWindowHandle::Xcb(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
        return None;
    };
    let xid = handle.window.get();
    let enabled = mode != NativeVibrancyMode::Off;
    let blur = enabled && blur_radius > 0.0;
    let probe = cx.background_executor().spawn(async move {
        let (connection, _) = x11rb::connect(None)?;
        let atom = connection.intern_atom(true, b"_KDE_NET_WM_BLUR_BEHIND_REGION")?;
        let geometry = enabled.then(|| connection.get_geometry(xid)).transpose()?;
        let atom = atom.reply()?.atom;
        let mut composited = false;
        let mut advertised = false;
        if let Some(geometry) = geometry.map(|cookie| cookie.reply()).transpose()? {
            // Without an ARGB visual and a compositing manager, painting with
            // alpha would blend the theme against black instead of the desktop.
            let screen = connection
                .setup()
                .roots
                .iter()
                .position(|s| s.root == geometry.root)
                .ok_or_else(|| anyhow::anyhow!("X11 window has no matching screen"))?;
            let name = format!("_NET_WM_CM_S{screen}");
            let selection = connection.intern_atom(true, name.as_bytes())?.reply()?.atom;
            composited = geometry.depth == 32
                && selection != x11rb::NONE
                && connection.get_selection_owner(selection)?.reply()?.owner != x11rb::NONE;
            advertised = blur
                && composited
                && atom != x11rb::NONE
                && connection
                    .list_properties(geometry.root)?
                    .reply()?
                    .atoms
                    .contains(&atom);
        }
        Ok::<_, anyhow::Error>((connection, atom, composited, advertised))
    });
    Some(window.spawn(cx, async move |cx| {
        // A failed optional probe cannot establish that transparency is unavailable.
        let Ok((connection, atom, composited, advertised)) = probe.await else {
            return;
        };
        // Only a live window may touch the XID. An empty CARDINAL region follows
        // the whole window through resizes without a resize observer.
        let _ = cx.update(|window, cx| {
            if enabled && !composited {
                imp::apply_window_vibrancy(window, NativeVibrancyMode::Off, 0.0);
                unavailable(cx);
            }
            if atom == x11rb::NONE {
                return;
            }
            let request = if advertised {
                connection.change_property32(PropMode::REPLACE, xid, atom, AtomEnum::CARDINAL, &[])
            } else {
                connection.delete_property(xid, atom)
            };
            if let Ok(cookie) = request {
                cookie.ignore_error();
                let _ = connection.flush();
            }
        });
    }))
}

/// Maps 0..1 blur strength onto native window backdrop blur radius in points.
/// The strength applies to native blur only while in-app glass is visible so a hidden
/// slider value cannot silence window vibrancy. Low-power profiles keep the standard radius.
pub fn native_vibrancy_blur_radius(
    strength: f32,
    in_app_glass_enabled: bool,
    allow_background_blur: bool,
) -> f32 {
    if !allow_background_blur || !in_app_glass_enabled {
        return STANDARD_NATIVE_BLUR_RADIUS;
    }
    let s = if strength.is_finite() {
        strength.clamp(0.0, 1.0)
    } else {
        0.5
    };
    if s <= 0.5 {
        s * 40.0
    } else {
        20.0 + (s - 0.5) * 360.0
    }
}

pub fn apply_window_vibrancy(
    window: &mut Window,
    mode: NativeVibrancyMode,
    blur_radius: f32,
) -> VibrancySupport {
    imp::apply_window_vibrancy(window, mode, blur_radius)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_blur_radius_is_decoupled_from_hidden_slider_and_low_power() {
        // Reviewed sequence: strength 0%, in-app glass off, native vibrancy on -> still blurred.
        assert_eq!(native_vibrancy_blur_radius(0.0, false, true), 20.0);
        // Low-power profile disables background blur -> conservative standard radius.
        assert_eq!(native_vibrancy_blur_radius(1.0, true, false), 20.0);

        assert_eq!(native_vibrancy_blur_radius(0.0, true, true), 0.0);
        assert_eq!(native_vibrancy_blur_radius(0.25, true, true), 10.0);
        assert_eq!(native_vibrancy_blur_radius(0.5, true, true), 20.0);
        assert_eq!(native_vibrancy_blur_radius(0.75, true, true), 110.0);
        assert_eq!(native_vibrancy_blur_radius(1.0, true, true), 200.0);
        assert_eq!(native_vibrancy_blur_radius(f32::NAN, true, true), 20.0);
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::{ffi::c_void, mem, sync::OnceLock};

    use objc2_app_kit::NSView;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    use super::*;

    type DefaultConnectionFn = unsafe extern "C" fn() -> *mut c_void;
    type SetWindowBlurRadiusFn = unsafe extern "C" fn(*mut c_void, usize, i32) -> i32;

    struct CgsFunctions {
        default_connection: DefaultConnectionFn,
        set_window_blur_radius: SetWindowBlurRadiusFn,
    }

    static CGS_FUNCTIONS: OnceLock<Option<CgsFunctions>> = OnceLock::new();

    pub(super) const AVAILABLE_MODES: &[NativeVibrancyMode] =
        &[NativeVibrancyMode::Off, NativeVibrancyMode::System];

    pub(super) fn apply_window_vibrancy(
        window: &mut Window,
        mode: NativeVibrancyMode,
        blur_radius: f32,
    ) -> VibrancySupport {
        match mode {
            NativeVibrancyMode::Off => {
                set_window_server_blur_radius(window, 0);
                window.set_background_appearance(WindowBackgroundAppearance::Opaque);
                VibrancySupport::Supported
            }
            NativeVibrancyMode::System | NativeVibrancyMode::Mica | NativeVibrancyMode::Acrylic => {
                if apply_window_server_blur(window, blur_radius) {
                    VibrancySupport::Supported
                } else {
                    set_window_server_blur_radius(window, 0);
                    window.set_background_appearance(WindowBackgroundAppearance::Blurred);
                    VibrancySupport::Fallback {
                        reason: "window-server blur unavailable; using NSVisualEffectView material",
                    }
                }
            }
        }
    }

    fn cgs_functions() -> Option<&'static CgsFunctions> {
        CGS_FUNCTIONS
            .get_or_init(|| {
                // Resolve at runtime so no private symbols are linked or required at launch.
                unsafe {
                    let connection =
                        libc::dlsym(libc::RTLD_DEFAULT, c"CGSDefaultConnectionForThread".as_ptr());
                    let radius =
                        libc::dlsym(libc::RTLD_DEFAULT, c"CGSSetWindowBackgroundBlurRadius".as_ptr());
                    if connection.is_null() || radius.is_null() {
                        return None;
                    }
                    Some(CgsFunctions {
                        default_connection: mem::transmute::<*mut c_void, DefaultConnectionFn>(
                            connection,
                        ),
                        set_window_blur_radius: mem::transmute::<
                            *mut c_void,
                            SetWindowBlurRadiusFn,
                        >(radius),
                    })
                }
            })
            .as_ref()
    }

    fn native_window_number(window: &Window) -> Option<usize> {
        // GPUI's Window shadows HasWindowHandle::window_handle; call via UFCS.
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return None;
        };
        unsafe {
            let view = handle.ns_view.cast::<NSView>().as_ref();
            let native_window = view.window()?;
            Some(native_window.windowNumber() as usize)
        }
    }

    fn set_window_server_blur_radius(window: &Window, radius: i32) -> bool {
        let Some(fns) = cgs_functions() else {
            return false;
        };
        let Some(window_number) = native_window_number(window) else {
            return false;
        };
        unsafe {
            let connection = (fns.default_connection)();
            if connection.is_null() {
                return false;
            }
            (fns.set_window_blur_radius)(connection, window_number, radius) == 0
        }
    }

    fn apply_window_server_blur(window: &mut Window, blur_radius: f32) -> bool {
        if !blur_radius.is_finite() {
            return false;
        }
        // Transparent appearance without GPUI's material view so CGS backdrop blur is visible.
        window.set_background_appearance(WindowBackgroundAppearance::Transparent);
        let radius = blur_radius.round().clamp(0.0, 255.0) as i32;
        set_window_server_blur_radius(window, radius)
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use std::{ffi::c_void, mem};

    use raw_window_handle::RawWindowHandle;
    use windows::Win32::{
        Foundation::HWND,
        Graphics::Dwm::{
            DWM_SYSTEMBACKDROP_TYPE, DWMSBT_MAINWINDOW, DWMSBT_NONE, DWMSBT_TRANSIENTWINDOW,
            DWMWA_SYSTEMBACKDROP_TYPE, DwmSetWindowAttribute,
        },
        UI::WindowsAndMessaging::{GWL_EXSTYLE, GetWindowLongW, WS_EX_NOREDIRECTIONBITMAP},
    };

    use super::*;

    pub(super) const AVAILABLE_MODES: &[NativeVibrancyMode] = &[
        NativeVibrancyMode::Off,
        NativeVibrancyMode::System,
        NativeVibrancyMode::Mica,
        NativeVibrancyMode::Acrylic,
    ];

    pub(super) fn apply_window_vibrancy(
        window: &mut Window,
        mode: NativeVibrancyMode,
        blur_radius: f32,
    ) -> VibrancySupport {
        let hwnd = match window_hwnd(window) {
            Ok(hwnd) => hwnd,
            Err(reason) => return VibrancySupport::Unsupported { reason },
        };
        // GPUI's non-DirectComposition swap chain ignores per-pixel alpha.
        let composited =
            unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } & WS_EX_NOREDIRECTIONBITMAP.0 as i32 != 0;
        if mode == NativeVibrancyMode::Off || !composited {
            let _ = set_system_backdrop(hwnd, DWMSBT_NONE);
            window.set_background_appearance(WindowBackgroundAppearance::Opaque);
            return if mode == NativeVibrancyMode::Off {
                VibrancySupport::Supported
            } else {
                VibrancySupport::Unsupported {
                    reason: "DirectComposition is disabled",
                }
            };
        }

        // Set the swap-chain clear mode first: GPUI also updates the Win32 accent.
        window.set_background_appearance(WindowBackgroundAppearance::Transparent);
        let backdrop = if mode == NativeVibrancyMode::Mica {
            DWMSBT_MAINWINDOW
        } else {
            // Acrylic samples the desktop behind the window; Mica samples wallpaper.
            DWMSBT_TRANSIENTWINDOW
        };
        if blur_radius > 0.0 && set_system_backdrop(hwnd, backdrop).is_ok() {
            return VibrancySupport::Supported;
        }
        let _ = set_system_backdrop(hwnd, DWMSBT_NONE);
        VibrancySupport::Transparent
    }

    fn window_hwnd(window: &Window) -> Result<HWND, &'static str> {
        // GPUI's Window has its own window_handle() → AnyWindowHandle, which
        // shadows the raw-window-handle trait.  Use UFCS to call the trait.
        let handle = raw_window_handle::HasWindowHandle::window_handle(window)
            .map_err(|_| "window handle is unavailable")?;
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return Err("window is not a Win32 window");
        };
        Ok(HWND(handle.hwnd.get() as *mut c_void))
    }

    fn set_system_backdrop(
        hwnd: HWND,
        backdrop: DWM_SYSTEMBACKDROP_TYPE,
    ) -> windows::core::Result<()> {
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                (&raw const backdrop).cast(),
                mem::size_of_val(&backdrop) as u32,
            )
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod imp {
    use super::*;

    pub(super) const AVAILABLE_MODES: &[NativeVibrancyMode] = &[
        NativeVibrancyMode::Off,
        #[cfg(target_os = "linux")]
        NativeVibrancyMode::System,
    ];

    pub(super) fn apply_window_vibrancy(
        window: &mut Window,
        mode: NativeVibrancyMode,
        blur_radius: f32,
    ) -> VibrancySupport {
        if cfg!(target_os = "linux") && mode != NativeVibrancyMode::Off {
            // Wayland negotiates ext-background-effect or KDE blur in GPUI.
            // Both backends retain per-pixel alpha without a blur provider.
            window.set_background_appearance(if blur_radius > 0.0 {
                WindowBackgroundAppearance::Blurred
            } else {
                WindowBackgroundAppearance::Transparent
            });
            return VibrancySupport::Transparent;
        }
        // Only the frame is transparent; this does not enable native blur.
        let background = if cfg!(target_os = "linux")
            && matches!(
                window.window_decorations(),
                gpui::Decorations::Client { .. }
            ) {
            WindowBackgroundAppearance::Transparent
        } else {
            WindowBackgroundAppearance::Opaque
        };
        window.set_background_appearance(background);
        match mode {
            NativeVibrancyMode::Off => VibrancySupport::Supported,
            _ => VibrancySupport::Unsupported {
                reason: "native vibrancy is unsupported on this platform",
            },
        }
    }
}
