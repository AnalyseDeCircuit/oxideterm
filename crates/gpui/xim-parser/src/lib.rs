//! A parser for reading and writing the X Input Method protocol.
//!
//! This is intended to be used as a building block for higher level libraries. See the
//! [`xim`] crate for an example.
//!
//! [`xim`]: https://crates.io/crates/xim

#![allow(clippy::uninlined_format_args, clippy::needless_borrow)]
#![forbid(unsafe_code, future_incompatible)]
#![no_std]

extern crate alloc;

#[cfg(any(test, feature = "std"))]
extern crate std;

use alloc::vec::Vec;

pub mod attrs;
mod parser;

pub use parser::*;

pub fn write_extend_vec(f: impl XimWrite, out: &mut Vec<u8>) {
    let from = out.len();
    out.extend(core::iter::repeat(0).take(f.size()));
    f.write(&mut Writer::new(&mut out[from..]));
}

pub fn write_to_vec(f: impl XimWrite) -> Vec<u8> {
    let mut out: Vec<u8> = core::iter::repeat(0).take(f.size()).collect();
    f.write(&mut Writer::new(&mut out));
    out
}
