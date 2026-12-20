//! Editable command drafts, paced sends and per-pane ownership for the terminal command bar.
pub mod compact;
pub mod cwd;
pub mod directory;
pub mod dock;
mod panel;
mod state;
pub mod suggestions;
pub mod toolbar;
pub use oxideterm_terminal_encoding::command_sender::{
    TerminalSenderFrame, TerminalSenderInputMode, TerminalSenderPacing,
};
pub use panel::{ExpandedSender, SenderAction, SenderPanelFrame};
pub use state::*;
