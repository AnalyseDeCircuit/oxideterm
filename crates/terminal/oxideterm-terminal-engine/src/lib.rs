//! Transport-independent, ordered terminal stream processing.
//! Hosts own the grid, its lock, protocol replies and scheduling.

mod dispatch;
pub mod graphics;
mod parser;
pub mod size;

pub use dispatch::{Dispatch, Input, PreparedText, TerminalEngine};
pub use parser::{
    EDITOR_CLIPBOARD_TEXT_LIMIT, EDITOR_PROTOCOL_PAYLOAD_LIMIT, OXIDETERM_REMOTE_METADATA_OSC,
    ShellEvent, TerminalParser,
};
pub use size::TerminalSize;
