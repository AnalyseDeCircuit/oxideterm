//! A transport-independent terminal grid, parser, and snapshot renderer.

pub mod convert;
pub use oxideterm_terminal_engine::attributes::LegacyKeys;
pub use oxideterm_terminal_engine::attributes::SizedCell;
pub use oxideterm_terminal_engine::clear_terminal_buffer;
pub use oxideterm_terminal_engine::signals;
mod emulator;
pub mod graphics;
mod grid_text;
mod logical_context;
pub mod logical_viewport;
pub mod palette;
pub mod search;
pub mod selection;
pub mod size;
mod snapshot;

pub use emulator::{TerminalEmulator, TerminalEmulatorEvent, TerminalEmulatorEvents};
pub use graphics::{TerminalGraphicsState, terminal_image_data_bytes};
pub use grid_text::{
    GridTextExtractMode, GridTextExtractRequest, GridTextExtractResult, TerminalRetainedBounds,
    extract_grid_text_from_term, extract_visible_grid_text, retained_grid_bounds_from_term,
};
pub use logical_context::{HttpProbe, TerminalLogicalText};
pub use logical_viewport::{
    LogicalDisplayRow, LogicalPhysicalSegment, LogicalRowKind, LogicalViewport,
    LogicalViewportAnchor, LogicalViewportRequest, MAX_LOGICAL_CHAIN_SEGMENTS,
    MAX_LOGICAL_VIEWPORT_SEGMENTS, capture_logical_viewport_from_term,
};
pub use oxideterm_terminal_engine::screen::{
    ClipboardType, TERMINAL_EMULATION_MODES, TermMode, TerminalEmulationMode,
};
pub use oxideterm_terminal_engine::unicode::UnicodeWidthPolicy;
pub use palette::TerminalPalette;
pub use search::{TerminalSearchMatch, TerminalSearchRange};
pub use selection::TerminalSelectionRange;
pub use size::TerminalSize;
pub use snapshot::{
    GraphicsOptions, KittyFileTransmissionControl, KittyFileTransmissionPrompt, LayoutEdit,
    SnapshotRows, TerminalAttrs, TerminalCell, TerminalColor, TerminalCursorShape,
    TerminalImageAnimationState, TerminalImageData, TerminalImageFrame, TerminalImageId,
    TerminalImageProtocol, TerminalImageSnapshot, TerminalLogicalContext,
    TerminalLogicalContextRow, TerminalLogicalMember, TerminalRow, TerminalSnapshot,
    TerminalSnapshotRowReuse, TerminalStyleOrigin, TerminalUnderlineStyle,
};
