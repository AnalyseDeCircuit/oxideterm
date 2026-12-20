// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{plugin_host, plugin_ui};
use gpui::ListState;
pub(crate) use oxideterm_gpui_settings_view::plugin_manager::PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX;
pub use oxideterm_gpui_settings_view::plugin_manager::PluginManagerTab as NativePluginManagerTab;
use oxideterm_gpui_settings_view::plugin_manager::{PluginPage, PluginPagination};
use std::{
    collections::{HashSet, VecDeque},
    path::PathBuf,
};
use zeroize::Zeroizing;
mod presentation;
pub mod view;
pub use presentation::{ManagerAction, ManagerStyle, ManagerView};
mod listing;
pub use listing::*;
#[cfg(test)]
mod tests;
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NativePluginManagerOperationStatus {
    Idle,
    Busy(String),
    Success(String),
    Error(String),
}

#[derive(PartialEq, Eq)]
pub struct NativePluginPendingOverwrite {
    pub plugin_id: String,
    pub expected_id: Option<String>,
    pub download_url: Zeroizing<String>,
    pub checksum: Option<String>,
}

impl std::fmt::Debug for NativePluginPendingOverwrite {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NativePluginPendingOverwrite")
            .field("plugin_id", &self.plugin_id)
            .field("expected_id", &self.expected_id)
            .field("download_url", &"<redacted>")
            .field("checksum_present", &self.checksum.is_some())
            .finish()
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct NativePluginDiagnosticKey {
    plugin_dir: PathBuf,
    plugin_id: Option<String>,
    message: String,
}

impl From<&plugin_host::NativePluginDiagnostic> for NativePluginDiagnosticKey {
    fn from(diagnostic: &plugin_host::NativePluginDiagnostic) -> Self {
        // Use the complete diagnostic identity so dismissing one warning cannot hide a later, different failure.
        Self {
            plugin_dir: diagnostic.plugin_dir.clone(),
            plugin_id: diagnostic.plugin_id.clone(),
            message: diagnostic.message.clone(),
        }
    }
}

pub enum NativePluginManagerDelivery {
    CatalogHistories {
        expected: Vec<plugin_host::NativePluginRegistryEntry>,
        results: Vec<(
            String,
            Result<plugin_host::NativePluginRegistryEntry, String>,
        )>,
    },
    Install {
        expected_id: Option<String>,
        download_url: Zeroizing<String>,
        checksum: Option<String>,
        outcome: NativePluginInstallOutcome,
    },
    LocalPackageInspected {
        source_name: String,
        result: Result<(Zeroizing<Vec<u8>>, plugin_host::NativePluginPackagePreview), String>,
    },
    LocalPackageInstalled {
        plugin_id: String,
        result: Result<plugin_host::NativePluginUrlInstallResult, String>,
    },
    LoadMarketplace(Option<plugin_host::NativePluginRegistryIndex>),
    CheckUpdates(Option<Vec<plugin_host::NativePluginRegistryEntry>>),
}

pub enum NativePluginInstallOutcome {
    Installed(plugin_host::NativePluginUrlInstallResult),
    Conflict { plugin_id: String },
    Failed,
}

pub struct NativePluginPendingLocalInstall {
    pub source_name: String,
    pub package_bytes: Zeroizing<Vec<u8>>,
    pub preview: plugin_host::NativePluginPackagePreview,
    pub installed_version: Option<String>,
}

pub struct NativePluginInstallRequest {
    pub expected_id: Option<String>,
    pub download_url: Zeroizing<String>,
    pub checksum: Option<String>,
    pub overwrite: bool,
}

pub struct NativePluginInstallTarget {
    pub expected_id: Option<String>,
    pub name: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NativePluginMarketplaceLoadState {
    #[default]
    NotLoaded,
    Cached,
    Loading,
    Loaded,
    Failed,
}

/// Owns the native plugin management and plugin-sidebar UI state.
pub struct NativePluginManagerState {
    pub section_list_state: ListState,
    pub active_tab: NativePluginManagerTab,
    pub previous_tab: NativePluginManagerTab,
    pub pagination: [PluginPagination; 2],
    pub install_url_draft: String,
    pub install_checksum_draft: String,
    pub registry_url_draft: String,
    pub marketplace_search_draft: String,
    pub marketplace_tag: Option<String>,
    pub installed_tag: Option<String>,
    pub marketplace_updates_only: bool,
    pub marketplace_expanded_ids: HashSet<String>,
    pub package_manager_expanded: bool,
    pub marketplace_entries: Vec<plugin_host::NativePluginRegistryEntry>,
    pub catalog_version: u32,
    pub history_page_ids: Vec<String>,
    pub pending_histories: HashSet<String>,
    pub failed_histories: HashSet<String>,
    pub marketplace_load_state: NativePluginMarketplaceLoadState,
    pub available_updates: Vec<plugin_host::NativePluginRegistryEntry>,
    pub operation_status: NativePluginManagerOperationStatus,
    pub pending_overwrite: Option<NativePluginPendingOverwrite>,
    pub pending_local_install: Option<NativePluginPendingLocalInstall>,
    pub install_queue: VecDeque<NativePluginInstallRequest>,
    pub active_install: Option<NativePluginInstallTarget>,
    pub failed_install_ids: HashSet<String>,
    pub expanded_plugin_ids: HashSet<String>,
    pub dismissed_diagnostic_keys: HashSet<NativePluginDiagnosticKey>,
    pub active_sidebar_panel: Option<plugin_ui::NativePluginSidebarPanelSelection>,
}

impl NativePluginManagerState {
    pub fn input_value(
        &self,
        input: oxideterm_gpui_settings_view::SettingsInput,
    ) -> Option<String> {
        use oxideterm_gpui_settings_view::{SettingsInput::*, plugin_manager::tab_index};
        let page = |tab| self.pagination[tab_index(tab)];
        use NativePluginManagerTab::{Installed, Marketplace};
        Some(match input {
            NativePluginInstallUrl => self.install_url_draft.clone(),
            NativePluginInstallChecksum => self.install_checksum_draft.clone(),
            NativePluginRegistryUrl => self.registry_url_draft.clone(),
            NativePluginMarketplaceSearch => self.marketplace_search_draft.clone(),
            NativePluginInstalledPageSize => page(Installed).page_size.to_string(),
            NativePluginMarketplacePageSize => page(Marketplace).page_size.to_string(),
            NativePluginInstalledPageJump => (page(Installed).page + 1).to_string(),
            NativePluginMarketplacePageJump => (page(Marketplace).page + 1).to_string(),
            _ => return None,
        })
    }
    pub fn change_page(
        &mut self,
        tab: NativePluginManagerTab,
        page: usize,
        page_size: Option<usize>,
    ) {
        use gpui::px;
        use oxideterm_gpui_settings_view::plugin_manager::tab_index;
        let pagination = &mut self.pagination[tab_index(tab)];
        if let Some(page_size) = page_size {
            pagination.set_page_size(page_size);
        } else {
            pagination.page = page;
        }
        self.section_list_state.splice(
            PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX
                ..PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX + 1,
            1,
        );
        self.section_list_state.scroll_to(gpui::ListOffset {
            item_ix: PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX,
            offset_in_item: px(0.0),
        });
    }

    pub fn new() -> Self {
        Self {
            section_list_state: PluginPage::list_state(true),
            active_tab: NativePluginManagerTab::Installed,
            previous_tab: NativePluginManagerTab::Installed,
            pagination: [PluginPagination::default(); 2],
            install_url_draft: String::new(),
            install_checksum_draft: String::new(),
            registry_url_draft: String::new(),
            marketplace_search_draft: String::new(),
            marketplace_tag: None,
            installed_tag: None,
            marketplace_updates_only: false,
            marketplace_expanded_ids: HashSet::new(),
            package_manager_expanded: false,
            marketplace_entries: Vec::new(),
            catalog_version: 1,
            history_page_ids: Vec::new(),
            pending_histories: HashSet::new(),
            failed_histories: HashSet::new(),
            marketplace_load_state: NativePluginMarketplaceLoadState::NotLoaded,
            available_updates: Vec::new(),
            operation_status: NativePluginManagerOperationStatus::Idle,
            pending_overwrite: None,
            pending_local_install: None,
            install_queue: VecDeque::new(),
            active_install: None,
            failed_install_ids: HashSet::new(),
            expanded_plugin_ids: HashSet::new(),
            dismissed_diagnostic_keys: HashSet::new(),
            active_sidebar_panel: None,
        }
    }

    pub fn install_pending(&self, id: Option<&str>) -> bool {
        self.active_install
            .as_ref()
            .is_some_and(|active| active.expected_id.as_deref() == id)
            || self
                .install_queue
                .iter()
                .any(|request| request.expected_id.as_deref() == id)
            || self
                .pending_overwrite
                .as_ref()
                .is_some_and(|pending| pending.expected_id.as_deref() == id)
    }

    pub fn enqueue_install(&mut self, request: NativePluginInstallRequest) -> bool {
        if self.install_pending(request.expected_id.as_deref()) {
            return false;
        }
        if let Some(id) = &request.expected_id {
            self.failed_install_ids.remove(id);
        }
        self.install_queue.push_back(request);
        true
    }

    pub fn cancel_queued_install(&mut self, id: Option<&str>) {
        self.install_queue
            .retain(|request| request.expected_id.as_deref() != id);
    }
}

impl NativePluginManagerState {
    pub fn update<R>(&mut self, update: impl FnOnce(&mut Self) -> R) -> R {
        let manager = self;
        let filters = (
            manager.marketplace_search_draft.clone(),
            manager.marketplace_tag.clone(),
            manager.marketplace_updates_only,
        );
        let result = update(manager);
        if filters
            != (
                manager.marketplace_search_draft.clone(),
                manager.marketplace_tag.clone(),
                manager.marketplace_updates_only,
            )
        {
            manager.pagination[1].page = 0;
        }
        result
    }
}
