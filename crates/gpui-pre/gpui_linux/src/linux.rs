// OxideTerm modification: honor the startup display preference without requiring an unavailable backend.
mod dispatcher;
mod display_connection;
mod headless;
mod keyboard;
mod platform;
#[cfg(any(feature = "wayland", feature = "x11"))]
mod power;
mod system_notifications;
#[cfg(any(feature = "wayland", feature = "x11"))]
mod text_system;
#[cfg(feature = "wayland")]
mod wayland;
#[cfg(feature = "x11")]
mod x11;

#[cfg(any(feature = "wayland", feature = "x11"))]
mod xdg_desktop_portal;

pub use dispatcher::*;
pub(crate) use display_connection::{Backend, DisplayConnection, select_backend};
pub(crate) use headless::*;
pub(crate) use keyboard::*;
pub(crate) use platform::*;
#[cfg(any(feature = "wayland", feature = "x11"))]
pub(crate) use text_system::*;
#[cfg(feature = "wayland")]
pub(crate) use wayland::*;
#[cfg(feature = "x11")]
pub(crate) use x11::*;

use std::rc::Rc;

use gpui::WindowingModes;

const DISPLAY_PROTOCOL_ENV: &str = "OXIDETERM_DISPLAY_PROTOCOL";

fn configured_windowing_modes(
    protocol: Option<&str>,
    has_wayland_display: bool,
    has_x11_display: bool,
) -> WindowingModes {
    match protocol
        .map(|value| value.trim().to_ascii_lowercase())
        .as_deref()
    {
        None | Some("auto") => WindowingModes::all(),
        Some("wayland") if cfg!(feature = "wayland") && has_wayland_display => {
            WindowingModes::WAYLAND | WindowingModes::HEADLESS
        }
        Some("x11") if cfg!(feature = "x11") && has_x11_display => {
            WindowingModes::X11 | WindowingModes::HEADLESS
        }
        Some(protocol @ ("wayland" | "x11")) => {
            log::warn!("{DISPLAY_PROTOCOL_ENV}={protocol} is unavailable; falling back to auto.");
            WindowingModes::all()
        }
        Some(_) => {
            log::warn!(
                "Invalid {DISPLAY_PROTOCOL_ENV}; expected auto, wayland, or x11. Falling back to auto."
            );
            WindowingModes::all()
        }
    }
}

/// Returns the default platform implementation for the current OS.
///
/// A windowed platform connects to the display server the process environment names, or starts
/// headless when it names none, and can switch between those modes later. A headless platform
/// stays headless.
pub fn current_platform(headless: bool) -> Rc<dyn gpui::Platform> {
    if headless || std::env::var_os("GPUI_HEADLESS").is_some() {
        linux_platform(WindowingModes::HEADLESS)
    } else {
        let protocol = std::env::var(DISPLAY_PROTOCOL_ENV).ok();
        let has_display = |name| std::env::var_os(name).is_some_and(|value| !value.is_empty());
        linux_platform(configured_windowing_modes(
            protocol.as_deref(),
            has_display("WAYLAND_DISPLAY"),
            has_display("DISPLAY"),
        ))
    }
}

/// Returns a platform that may switch among `allowed_modes`.
///
/// It starts windowed in the process's own environment, or headless if that names no allowed
/// display server. Set another initial mode with [`gpui::Application::with_windowing`].
pub fn linux_platform(allowed_modes: WindowingModes) -> Rc<dyn gpui::Platform> {
    Rc::new(LinuxPlatform::new(allowed_modes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_protocol_only_restricts_modes_when_available() {
        let all = WindowingModes::all();
        let wayland = if cfg!(feature = "wayland") {
            WindowingModes::WAYLAND | WindowingModes::HEADLESS
        } else {
            all
        };
        let x11 = if cfg!(feature = "x11") {
            WindowingModes::X11 | WindowingModes::HEADLESS
        } else {
            all
        };
        for (protocol, has_wayland, has_x11, expected) in [
            (None, true, true, all),
            (Some(" Auto "), true, true, all),
            (Some("WAYLAND"), true, true, wayland),
            (Some("wayland"), false, true, all),
            (Some(" x11 "), true, true, x11),
            (Some("x11"), true, false, all),
            (Some("invalid"), true, true, all),
        ] {
            assert_eq!(
                configured_windowing_modes(protocol, has_wayland, has_x11),
                expected,
                "{protocol:?} with Wayland={has_wayland} and X11={has_x11}"
            );
        }
    }
}
