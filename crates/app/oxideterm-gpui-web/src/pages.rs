//! Desktop views receive only the operations supported by this workspace.
mod catalog;
mod cloud;
mod topology;

use crate::host::Workspace;
use gpui::{prelude::*, *};
pub(crate) use oxideterm_gpui_settings_view::plugin_manager::PluginManagerTab;
use oxideterm_gpui_ui::icons::LucideIcon;
use oxideterm_settings::PluginMarketplaceSort;
use oxideterm_workspace::TabId;
use std::{cell::OnceCell, collections::HashMap};
const OFFICIAL_PLUGIN_MARKETPLACE_HOME: &str =
    "https://github.com/AnalyseDeCircuit/oxideterm-plugins";

pub struct PagesState {
    pub(crate) canvases: HashMap<TabId, Entity<oxideterm_gpui_host_tools::ConnectionCanvasView>>,
    plugin_list: OnceCell<ListState>,
    pub(crate) plugin_tab: PluginManagerTab,
    plugin_previous_tab: PluginManagerTab,
    pub(crate) catalog: catalog::Catalog,
    sync: OnceCell<cloud::Preview>,
}

impl Default for PagesState {
    fn default() -> Self {
        Self {
            canvases: HashMap::new(),
            plugin_list: OnceCell::new(),
            plugin_tab: PluginManagerTab::Marketplace,
            plugin_previous_tab: PluginManagerTab::Marketplace,
            catalog: Default::default(),
            sync: OnceCell::new(),
        }
    }
}
