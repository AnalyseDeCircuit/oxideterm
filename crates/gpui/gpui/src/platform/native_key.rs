//! Optional physical metadata for the synchronous native key callback. Shortcut
//! matching, IME and synthetic Keystrokes keep their logical representation.
use std::cell::Cell;

/// Native key data before normalization for logical shortcut matching.
#[derive(Clone, Copy, Default)]
pub struct NativeKey {
    /// Stable per-backend identity. Zero means the platform did not supply one.
    pub physical: u32,
    /// Keypad or sided modifier, when distinguishable.
    pub name: Option<&'static str>,
    /// Character in the active layout with no modifiers.
    pub unshifted: Option<char>,
    /// Character with Shift applied, when available.
    pub shifted: Option<char>,
    /// Reference PC layout character at the same physical key.
    pub base: Option<char>,
    /// Shift state before symbol normalization.
    pub shift: bool,
    /// Active Caps Lock, if reported by the backend.
    pub caps_lock: bool,
    /// Active Num Lock, if reported by the backend.
    pub num_lock: bool,
    /// Distinct Hyper and Meta keys on layouts that expose them.
    pub hyper: bool,
    /// Meta is distinct from both Alt and the platform shortcut modifier.
    pub meta: bool,
    /// Native repeat identity when a backend coalesces synthetic releases.
    pub repeat: bool,
    /// Original Windows console fields, never synthesized on other hosts.
    pub windows: Option<WindowsKey>,
}

/// Native Windows keyboard record fields.
#[derive(Clone, Copy)]
pub struct WindowsKey {
    /// Virtual key from WPARAM.
    pub virtual_key: u16,
    /// Hardware scan code from LPARAM.
    pub scan: u16,
    /// Console control flags including extended and lock bits.
    pub state: u16,
    /// Repeat count coalesced by Windows.
    pub repeat: u16,
}

thread_local! {
    static CURRENT: Cell<Option<NativeKey>> = const { Cell::new(None) };
}

impl NativeKey {
    /// Never stores committed text. Nested callbacks restore their caller's context.
    pub fn dispatch<R>(self, callback: impl FnOnce() -> R) -> R {
        struct Restore(Option<NativeKey>);
        impl Drop for Restore {
            fn drop(&mut self) {
                CURRENT.set(self.0);
            }
        }
        let _restore = Restore(CURRENT.replace(Some(self)));
        callback()
    }

    /// Metadata for the native callback, or empty for synthetic input.
    pub fn current() -> Self {
        CURRENT.get().unwrap_or_default()
    }

    /// US reference layout, without translating the user's active layout.
    pub fn pc_base(scan: u16) -> Option<char> {
        let (start, row): (u16, &[u8]) = match scan {
            2..=13 => (2, b"1234567890-="),
            16..=27 => (16, b"qwertyuiop[]"),
            30..=41 => (30, b"asdfghjkl;'`"),
            43..=53 => (43, b"\\zxcvbnm,./"),
            _ => return None,
        };
        Some(row[(scan - start) as usize] as char)
    }
}
