// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
use std::borrow::Cow;
use std::fmt::{self, Debug, Formatter};
use std::process::ExitStatus;
use std::sync::Arc;

use crate::screen::ClipboardType;
use crate::attributes::Rgb;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum NotificationWhen {
    Always,
    Unfocused,
    Invisible,
}

impl NotificationWhen {
    pub fn allows(self, visible: bool, focused: bool) -> bool {
        match self {
            Self::Always => true,
            Self::Unfocused => !focused,
            Self::Invisible => !visible && !focused,
        }
    }
}

/// Terminal event.
///
/// These events instruct the UI over changes that can't be handled by the terminal emulation layer
/// itself.
#[derive(Clone)]
pub enum Event {
    MimeClipboard(Arc<crate::clipboard::Request>),
    ProgramResume(Arc<zeroize::Zeroizing<Vec<u8>>>),
    Activity(crate::signals::Signals),
    /// Grid has changed possibly requiring a mouse cursor shape change.
    MouseCursorDirty,

    /// Window title change.
    Title(String),

    /// Reset to the default window title.
    ResetTitle,

    /// Request to store a text string in the clipboard.
    ClipboardStore(ClipboardType, String),

    /// Request to write the contents of the clipboard to the PTY.
    ///
    /// The attached function is a formatter which will correctly transform the clipboard content
    /// into the expected escape sequence format.
    ClipboardLoad(ClipboardType, Arc<dyn Fn(&str) -> String + Sync + Send + 'static>),

    /// Request to write the RGB value of a color to the PTY.
    ///
    /// The attached function is a formatter which will correctly transform the RGB color into the
    /// expected escape sequence format.
    ColorRequest(usize, Arc<dyn Fn(Rgb) -> String + Sync + Send + 'static>),
    ColorBatch(crate::screen::color::ColorBatch),

    /// Request the host's color preference, independent of application palette overrides.
    ColorSchemeRequest,

    /// Write some text to the PTY.
    PtyWrite(String),
    PtyWriteC1(Vec<u8>),

    /// Request to write the text area size.
    TextAreaSizeRequest(Arc<dyn Fn(WindowSize) -> String + Sync + Send + 'static>),

    /// Cursor blinking state has changed.
    CursorBlinkingChange,

    /// New terminal content available.
    Wakeup,

    /// Terminal bell ring.
    Bell,

    /// Untrusted requests carry no text and grant no permission.
    Notification(NotificationWhen),

    /// Shutdown request.
    Exit,

    /// Child process exited.
    ChildExit(ExitStatus),
}

impl Debug for Event {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Event::ClipboardStore(ty, _) => write!(f, "ClipboardStore({ty:?})"),
            Event::ClipboardLoad(ty, _) => write!(f, "ClipboardLoad({ty:?})"),
            Event::TextAreaSizeRequest(_) => write!(f, "TextAreaSizeRequest"),
            Event::ColorRequest(index, _) => write!(f, "ColorRequest({index})"),
            Event::ColorBatch(_) => write!(f, "ColorBatch"),
            Event::ColorSchemeRequest => write!(f, "ColorSchemeRequest"),
            Event::PtyWrite(_) => write!(f, "PtyWrite"),
            Event::PtyWriteC1(_) => write!(f, "PtyWriteC1"),
            Event::Title(_) => write!(f, "Title"),
            Event::CursorBlinkingChange => write!(f, "CursorBlinkingChange"),
            Event::MouseCursorDirty => write!(f, "MouseCursorDirty"),
            Event::ResetTitle => write!(f, "ResetTitle"),
            Event::Wakeup => write!(f, "Wakeup"),
            Event::Bell => write!(f, "Bell"),
            Event::Notification(_) => write!(f, "Notification"),
            Event::Activity(_) => write!(f, "Activity"),
            Event::MimeClipboard(_) => write!(f, "MimeClipboard"),
            Event::ProgramResume(_) => write!(f, "ProgramResume"),
            Event::Exit => write!(f, "Exit"),
            Event::ChildExit(status) => write!(f, "ChildExit({status:?})"),
        }
    }
}

/// Byte sequences are sent to a `Notify` in response to some events.
pub trait Notify {
    /// Notify that an escape sequence should be written to the PTY.
    ///
    /// TODO this needs to be able to error somehow.
    fn notify<B: Into<Cow<'static, [u8]>>>(&self, _: B);
}

#[derive(Copy, Clone, Debug)]
pub struct WindowSize {
    pub num_lines: u16,
    pub num_cols: u16,
    pub cell_width: u16,
    pub cell_height: u16,
}

/// Types that are interested in when the display is resized.
pub trait OnResize {
    fn on_resize(&mut self, window_size: WindowSize);
}

/// Event Loop for notifying the renderer about terminal events.
pub trait EventListener {
    fn send_event(&self, _event: Event) {}
}

/// Null sink for events.
pub struct VoidListener;

impl EventListener for VoidListener {}
