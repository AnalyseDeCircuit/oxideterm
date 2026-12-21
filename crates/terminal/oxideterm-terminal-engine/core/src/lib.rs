//! Shared screen semantics for terminal parsing, image protocols and PTY adapters.
//! Derived from alacritty_terminal 0.26.0; see NOTICE and LICENSE-APACHE.

#![warn(rust_2018_idioms, future_incompatible)]
#![deny(clippy::all, clippy::if_not_else, clippy::enum_glob_use)]
#![cfg_attr(clippy, deny(warnings))]

mod clear;
pub mod parser;
pub mod stream;
pub mod sync;
pub mod event;
pub mod grid;
pub mod history;
pub mod index;
pub mod screen;
pub mod selection;
pub mod unicode;
pub mod vi_mode;

pub use grid::Grid;
pub use screen::Term;
pub use clear::clear_terminal_buffer;
pub use oxideterm_terminal_attributes as attributes;
pub use parser::TerminalParser;
pub(crate) use vte;
