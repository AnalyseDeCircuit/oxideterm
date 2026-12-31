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
    Fallback { reason: &'static str },
    Unsupported { reason: &'static str },
}

pub const STANDARD_NATIVE_BLUR_RADIUS: f32 = 20.0;

pub fn available_modes() -> &'static [NativeVibrancyMode] {
    imp::AVAILABLE_MODES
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
        Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute},
    };

    use super::*;

    const DWMWA_SYSTEMBACKDROP_TYPE: DWMWINDOWATTRIBUTE = DWMWINDOWATTRIBUTE(38);
    const DWMSBT_AUTO: i32 = 0;
    const DWMSBT_MAINWINDOW: i32 = 2;
    const DWMSBT_TRANSIENTWINDOW: i32 = 3;

    pub(super) const AVAILABLE_MODES: &[NativeVibrancyMode] = &[
        NativeVibrancyMode::Off,
        NativeVibrancyMode::System,
        NativeVibrancyMode::Mica,
        NativeVibrancyMode::Acrylic,
    ];

    pub(super) fn apply_window_vibrancy(
        window: &mut Window,
        mode: NativeVibrancyMode,
        _blur_radius: f32,
    ) -> VibrancySupport {
        match mode {
            NativeVibrancyMode::Off => {
                let _ = set_system_backdrop(window, DWMSBT_AUTO);
                window.set_background_appearance(WindowBackgroundAppearance::Opaque);
                VibrancySupport::Supported
            }
            NativeVibrancyMode::Acrylic => {
                if set_system_backdrop(window, DWMSBT_TRANSIENTWINDOW).is_err() {
                    window.set_background_appearance(WindowBackgroundAppearance::Blurred);
                    VibrancySupport::Fallback {
                        reason: "DWM acrylic backdrop is unavailable",
                    }
                } else {
                    window.set_background_appearance(WindowBackgroundAppearance::Transparent);
                    VibrancySupport::Supported
                }
            }
            NativeVibrancyMode::System | NativeVibrancyMode::Mica => {
                let backdrop = match mode {
                    NativeVibrancyMode::System => DWMSBT_MAINWINDOW,
                    NativeVibrancyMode::Mica => DWMSBT_MAINWINDOW,
                    _ => unreachable!(),
                };
                match set_system_backdrop(window, backdrop) {
                    Ok(()) => {
                        window.set_background_appearance(WindowBackgroundAppearance::Transparent);
                        VibrancySupport::Supported
                    }
                    Err(reason) => {
                        window.set_background_appearance(WindowBackgroundAppearance::Opaque);
                        VibrancySupport::Unsupported { reason }
                    }
                }
            }
        }
    }

    fn set_system_backdrop(window: &Window, backdrop: i32) -> Result<(), &'static str> {
        // GPUI's Window has its own window_handle() → AnyWindowHandle, which
        // shadows the raw-window-handle trait.  Use UFCS to call the trait.
        let handle = raw_window_handle::HasWindowHandle::window_handle(window)
            .map_err(|_| "window handle is unavailable")?;
        let RawWindowHandle::Win32(handle) = handle.as_raw() else {
            return Err("window is not a Win32 window");
        };
        let hwnd = HWND(handle.hwnd.get() as *mut c_void);
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_SYSTEMBACKDROP_TYPE,
                &backdrop as *const i32 as *const c_void,
                mem::size_of::<i32>() as u32,
            )
            .map_err(|_| "DWM system backdrop is unavailable")
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod imp {
    use super::*;

    pub(super) const AVAILABLE_MODES: &[NativeVibrancyMode] = &[NativeVibrancyMode::Off];

    pub(super) fn apply_window_vibrancy(
        window: &mut Window,
        mode: NativeVibrancyMode,
        _blur_radius: f32,
    ) -> VibrancySupport {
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
