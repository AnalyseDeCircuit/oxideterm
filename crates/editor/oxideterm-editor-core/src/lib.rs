// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! UI-independent editor core for OxideTerm.
//!
//! This crate owns text, cursor, selection, undo/redo, search, and other
//! byte-offset editor semantics. GPUI layers should adapt these primitives to
//! input, layout, and rendering instead of owning their own text model logic.

mod buffer;
mod cursor;
mod edit;
mod error;
mod find_matches;
mod line_index;
mod piece_table;
mod search;
mod selection;
mod types;
pub mod utf16;
mod word;

pub use buffer::{BufferChange, TextBuffer, TextSnapshot};
pub use cursor::Cursor;
pub use edit::{EditTransaction, SharedText, TextEdit};
pub use error::EditorError;
pub use find_matches::FindMatches;
pub use search::{FindMatch, FindOptions, find_all, literal_replacements, replace_all_transaction};
pub use selection::Selection;
pub use types::{BufferOffset, LineCol, TextRange};
pub use word::word_at;
