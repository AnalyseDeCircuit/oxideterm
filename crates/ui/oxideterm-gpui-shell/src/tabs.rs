pub mod geometry;
pub mod menu;
mod model;
pub mod rename;
pub mod scope;
pub mod strip;
pub use model::{
    GroupClose, RemovedTab, TabColor, TabContent, TabLayout, TabMountId, TabScope, tab_is_renamable,
};
