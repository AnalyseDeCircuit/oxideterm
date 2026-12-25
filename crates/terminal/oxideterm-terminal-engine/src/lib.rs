//! Transport-independent, ordered terminal stream processing.
//! Hosts own the grid, its lock, protocol replies and scheduling.

pub mod damage;
mod dispatch;
pub mod graphics;
pub mod size;

pub use dispatch::{Dispatch, Input, PreparedText, TerminalEngine};
pub use graphics::{GraphicsTarget, TerminalGraphicsState};
pub use oxideterm_terminal_engine_core::parser::{
    EDITOR_CLIPBOARD_TEXT_LIMIT, EDITOR_PROTOCOL_PAYLOAD_LIMIT, OXIDETERM_REMOTE_METADATA_OSC,
    ShellEvent, ShellInput, TerminalParser,
};
pub use oxideterm_terminal_engine_core::{
    attributes, clear_terminal_buffer, clipboard, event, grid, history, index, screen, selection,
    signals, stream, sync, unicode,
};
pub use size::TerminalSize;
