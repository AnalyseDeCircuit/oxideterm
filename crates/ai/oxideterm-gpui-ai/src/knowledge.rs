//! Knowledge document editing, indexing status, and Markdown preview.
pub mod editor;
pub mod page;
pub mod workspace;

#[cfg(not(target_family = "wasm"))]
pub mod settings;
