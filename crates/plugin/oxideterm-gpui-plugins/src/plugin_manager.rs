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
}

impl std::fmt::Debug for NativePluginInstallRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("NativePluginInstallRequest")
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
    DownloadProgress {
        ticket: u64,
        received: u64,
        total: Option<u64>,
    },
    Prepared {
        ticket: u64,
        result: Result<plugin_host::PreparedPluginInstall, plugin_host::PackageFailure>,
    },
    Install {
        expected_id: Option<String>,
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
    PreviewMarketplace(plugin_host::NativePluginRegistryIndex),
    CheckUpdates(Option<Vec<plugin_host::NativePluginRegistryEntry>>),
}

pub enum NativePluginInstallOutcome {
    Installed(plugin_host::PluginInstallReceipt),
    Failed(plugin_host::PackageFailure),
}

pub struct NativePluginPendingLocalInstall {
    pub source_name: String,
    pub package_bytes: Zeroizing<Vec<u8>>,
    pub preview: plugin_host::NativePluginPackagePreview,
    pub installed_version: Option<String>,
}

pub struct Preparation {
    pub ticket: u64,
    pub cancel: tokio_util::sync::CancellationToken,
    pub progress: Option<(u64, Option<u64>)>,
    pub ready: Option<plugin_host::PreparedPluginInstall>,
}

impl Drop for Preparation {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

pub struct NativePluginInstallRequest {
    pub release: Option<(String, Option<u64>)>,
    pub preparation: Option<Preparation>,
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

struct MarketplaceIndex {
    query: String,
    tag: Option<String>,
    sort: oxideterm_settings::PluginMarketplaceSort,
    updates_only: bool,
    rows: Vec<(usize, Option<String>)>,
    tags: Vec<String>,
}

struct MarketplaceListing {
    entry: plugin_host::NativePluginRegistryEntry,
    newer: Option<(String, String)>,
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
    pub catalog_preview: bool,
    marketplace_index: std::cell::RefCell<Option<std::rc::Rc<MarketplaceIndex>>>,
    listings:
        std::cell::RefCell<std::collections::HashMap<String, std::rc::Rc<MarketplaceListing>>>,
    pub history_page_ids: Vec<String>,
    pub pending_histories: HashSet<String>,
    pub failed_histories: HashSet<String>,
    pub marketplace_load_state: NativePluginMarketplaceLoadState,
    pub available_updates: Vec<plugin_host::NativePluginRegistryEntry>,
    pub operation_status: NativePluginManagerOperationStatus,
    pub pending_overwrite: Option<NativePluginPendingOverwrite>,
    pub pending_local_install: Option<NativePluginPendingLocalInstall>,
    pub install_queue: VecDeque<NativePluginInstallRequest>,
    pub(crate) next_ticket: u64,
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
            catalog_preview: false,
            marketplace_index: Default::default(),
            listings: Default::default(),
            history_page_ids: Vec::new(),
            pending_histories: HashSet::new(),
            failed_histories: HashSet::new(),
            marketplace_load_state: NativePluginMarketplaceLoadState::NotLoaded,
            available_updates: Vec::new(),
            operation_status: NativePluginManagerOperationStatus::Idle,
            pending_overwrite: None,
            pending_local_install: None,
            install_queue: VecDeque::new(),
            next_ticket: 0,
            active_install: None,
            failed_install_ids: HashSet::new(),
            expanded_plugin_ids: HashSet::new(),
            dismissed_diagnostic_keys: HashSet::new(),
            active_sidebar_panel: None,
        }
    }

    pub(crate) fn invalidate_marketplace(&mut self) {
        self.marketplace_index.get_mut().take();
        self.listings.get_mut().clear();
    }

    pub(crate) fn invalidate_history(&mut self, id: &str) {
        self.listings.get_mut().remove(id);
        if self.marketplace_updates_only {
            self.marketplace_index.get_mut().take();
        }
    }

    fn listing(
        &self,
        entry: &plugin_host::NativePluginRegistryEntry,
    ) -> std::rc::Rc<MarketplaceListing> {
        let mut listings = self.listings.borrow_mut();
        if let Some(found) = listings.get(&entry.id) {
            return found.clone();
        }
        let (entry, newer) = plugin_host::NativePluginRegistry::marketplace_listing(entry);
        let listing = std::rc::Rc::new(MarketplaceListing { entry, newer });
        listings.insert(listing.entry.id.clone(), listing.clone());
        listing
    }

    fn marketplace_index(
        &self,
        registry: &plugin_host::NativePluginRegistry,
        sort: oxideterm_settings::PluginMarketplaceSort,
    ) -> std::rc::Rc<MarketplaceIndex> {
        let mut cache = self.marketplace_index.borrow_mut();
        if let Some(index) = cache.as_ref()
            && index.sort == sort
            && index.query == self.marketplace_search_draft
            && index.tag == self.marketplace_tag
            && index.updates_only == self.marketplace_updates_only
        {
            return index.clone();
        }
        let installed = registry
            .plugins()
            .iter()
            .map(|p| (p.manifest.id.as_str(), p.manifest.version.as_str()))
            .collect::<std::collections::HashMap<_, _>>();
        let positions = self
            .marketplace_entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id.as_str(), i))
            .collect::<std::collections::HashMap<_, _>>();
        let query = self.marketplace_search_draft.trim().to_lowercase();
        let mut visible = self
            .marketplace_entries
            .iter()
            .filter(|entry| {
                native_plugin_marketplace_entry_visible(
                    entry,
                    &query,
                    self.marketplace_tag.as_deref(),
                    self.marketplace_updates_only,
                    installed.get(entry.id.as_str()).copied(),
                )
            })
            .collect::<Vec<_>>();
        sort_plugin_marketplace_entries(&mut visible, sort);
        let index = std::rc::Rc::new(MarketplaceIndex {
            query: self.marketplace_search_draft.clone(),
            tag: self.marketplace_tag.clone(),
            sort,
            updates_only: self.marketplace_updates_only,
            rows: visible
                .into_iter()
                .map(|entry| {
                    (
                        positions[entry.id.as_str()],
                        installed.get(entry.id.as_str()).map(|s| s.to_string()),
                    )
                })
                .collect(),
            tags: native_plugin_filter_tags(
                self.marketplace_entries
                    .iter()
                    .flat_map(|e| e.tags.as_deref().unwrap_or_default())
                    .map(String::as_str),
            ),
        });
        *cache = Some(index.clone());
        index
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

    pub fn preparation_mut(&mut self, ticket: u64) -> Option<&mut Preparation> {
        self.install_queue
            .iter_mut()
            .filter_map(|r| r.preparation.as_mut())
            .find(|p| p.ticket == ticket)
    }

    pub fn resolve_conflict(&mut self, overwrite: bool) {
        let Some(pending) = self.pending_overwrite.take() else {
            return;
        };
        if let Some(front) = self.install_queue.front_mut()
            && front.expected_id == pending.expected_id
        {
            if overwrite {
                front.overwrite = true;
            } else {
                self.install_queue.pop_front();
            }
        }
        self.operation_status = NativePluginManagerOperationStatus::Idle;
    }

    pub fn cancel_queued_install(&mut self, id: Option<&str>) {
        if self
            .pending_overwrite
            .as_ref()
            .is_some_and(|p| p.expected_id.as_deref() == id)
        {
            self.pending_overwrite = None;
        }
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
