//! Mount a [`TerminalView`], feed it output, and subscribe to [`TerminalViewEvent`]
//! to route input and terminal replies back to the same peer.

pub mod activity;
mod annotations;
pub mod context_menu;
pub mod element;
mod highlight;
mod host;
pub mod input;
pub mod links;
pub mod metrics;
mod search_bar;
pub mod selection;
pub mod semantic;
pub mod style;
pub mod surface;
pub mod theme;
pub mod timestamps;
mod view;

pub use annotations::{
    CommandMarkAnnotation, ImagePlayback, TerminalRenderedImage, TransientCommandHighlight,
};
pub use element::{
    TerminalCursorTrail, TerminalElement, TerminalElementLayout, TerminalLayoutCache,
    TerminalLongLineHorizontalScroll, TerminalScrollbar, terminal_visual_cursor_cell,
};
pub use host::{TerminalCanvasHost, TerminalElementInput};
pub use metrics::TerminalMetrics;
pub use search_bar::{TerminalSearchAction, TerminalSearchBar};
pub use surface::{TerminalEdgeInsets, TerminalSheetCorners};
pub use theme::TerminalUiTheme;
pub use timestamps::TerminalRowTimestampStore;
pub use view::{TerminalView, TerminalViewEvent, TerminalViewPreferences};

#[cfg(test)]
mod tests;
