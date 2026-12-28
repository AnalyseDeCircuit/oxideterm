// SPDX-License-Identifier: Apache-2.0
//
// This module was originally part of the `alacritty_terminal` crate, which is
// licensed under the Apache License, Version 2.0 and is part of the Alacritty
// project (https://github.com/alacritty/alacritty).
// Adapted by OxideTerm from vte 0.15.0, src/ansi.rs. See ../../NOTICE.

//! ANSI semantics: translate parsed controls into screen operations.
//! The byte parser owns framing and UTF-8 residuals, never terminal modes.

mod control;
mod csi;
mod esc;
mod handler;
mod modes;
pub(crate) mod osc;
mod processor;
mod sgr;
pub mod synchronized;

#[cfg(test)]
mod tests;

pub use crate::attributes::{CharsetIndex, Color, CursorShape, CursorStyle, NamedColor, Rgb, StandardCharset};
pub use control::C0;
pub use cursor_icon::CursorIcon;
pub use handler::Handler;
pub use modes::{
    ClearMode, KeyboardModes, KeyboardModesApplyBehavior, LineClearMode, Mode, ModifyOtherKeys,
    NamedMode, NamedPrivateMode, PrivateMode, ScpCharPath, ScpUpdateMode, TabulationClearMode,
};
pub use osc::Hyperlink;
pub use processor::Processor;
pub use sgr::Attr;
pub(crate) use sgr::attrs_from_sgr_parameters;
pub use synchronized::{StdSyncHandler, Timeout};
