//! Native pseudoterminal and child-process ownership, independent of display parsing.
#![cfg(not(target_family = "wasm"))]

use oxideterm_terminal_engine_core::event;

pub mod thread;
pub mod tty;

pub const READ_BUFFER_SIZE: usize = 0x10_0000;
