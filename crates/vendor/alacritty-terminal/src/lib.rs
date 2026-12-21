//! Alacritty - The GPU Enhanced Terminal.

#![warn(rust_2018_idioms, future_incompatible)]
#![deny(clippy::all, clippy::if_not_else, clippy::enum_glob_use)]
#![cfg_attr(clippy, deny(warnings))]

// The platform adapter and upstream fixtures must use the same screen types
// as the engine, including when native PTY support is not compiled.
pub use oxideterm_terminal_engine_core::{Grid, Term, event, grid, index, screen as term, selection, vi_mode, sync};
#[cfg(not(target_family = "wasm"))]
pub mod event_loop;
pub use vte;
#[cfg(not(target_family = "wasm"))]
pub use oxideterm_pty::{thread, tty};
