//! Platform-independent workspace chrome. Hosts provide feature content and own
//! window services; the shell owns frame layout, activity rails, tabs and split panes.
pub mod activity;
mod assets;
pub mod chrome;
pub mod context_panel;
mod frame;
mod host;
pub mod notifications;
pub mod overlays;
pub mod palette;
pub mod panes;
mod rails;
pub mod sessions;
pub mod shortcuts;
pub mod tabs;
pub mod titlebar;
pub mod toolbar_menu;
pub mod welcome;
pub mod zen;

pub use assets::PortableAssets;
pub use frame::WorkspaceShell;
pub use host::{ShellContent, ShellEnvironment, ShellFrameSlots, ShellHost, ShellRequest};
pub use rails::{
    ContextSidebarPanel, RailElements, RailSide, RailState, SidebarSection, WorkspaceRails,
    activity_rail, clamp_responsive_sidebar_width, rail_resize_capture,
    sidebar_resize_hotzone_origin, workspace_sidebar_resize_cursor,
};
