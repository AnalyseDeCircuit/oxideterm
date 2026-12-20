// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use gpui::Task;
#[cfg(test)]
use std::sync::atomic::AtomicUsize;
use std::{
    future::Future,
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use zeroize::Zeroizing;

mod discovery;

use super::plugin_lifecycle::{
    NativePluginConfirmDialog, NativePluginConfirmRequest, NativePluginOxideImportCoreResult,
    NativePluginOxideImportWorkerMessage, NativePluginOxidePostImportOptions,
    NativePluginProductUiEffect, NativePluginRuntimeDelivery, NativePluginSyncRequest,
    NativePluginTerminalRequest,
};
#[cfg(test)]
use super::plugin_lifecycle::{NativePluginSyncAction, NativePluginTerminalAction};

// Plugin-owned workers use bounded waits without involving the workspace heartbeat.
const NATIVE_PLUGIN_LIFECYCLE_TIMEOUT: Duration = Duration::from_secs(5);
const NATIVE_PLUGIN_DELIVERY_COALESCE_INTERVAL: Duration = Duration::from_millis(80);
const NATIVE_PLUGIN_RELEASE_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);
const NATIVE_PLUGIN_WORKSPACE_RELEASED_CODE: &str = "plugin_workspace_released";
const NATIVE_PLUGIN_MANAGED_INSTALL_CANCELLED_CODE: &str = "managed_plugin_install_cancelled";

fn plugin_request_audit_context(plugin_id: &str) -> Option<oxideterm_audit::AuditContext> {
    oxideterm_audit::AuditContext::current_request()
        .or_else(oxideterm_audit::AuditContext::current)
        .map(|mut context| {
            context.source = oxideterm_audit::AuditSource::Plugin;
            context.agent_id = Some(oxideterm_audit::redact(plugin_id));
            context
        })
}

fn plugin_management_audit(
    plugin_id: Option<&str>,
    action: &str,
) -> oxideterm_audit::AuditOperation {
    let context = oxideterm_audit::AuditContext::current_request()
        .or_else(oxideterm_audit::AuditContext::current)
        .map(|mut context| {
            if context.source == oxideterm_audit::AuditSource::Application {
                context.source = oxideterm_audit::AuditSource::User;
            }
            context.target = plugin_id.map(oxideterm_audit::redact);
            context
        });
    oxideterm_audit::AuditOperation::in_context(
        context.as_ref(),
        oxideterm_audit::AuditCategory::Configuration,
        action,
        None,
    )
}

pub(in crate::workspace) enum PluginWorkspaceEvent {
    ManagerDeliveryReady,
    RuntimeRequestsReady,
    RuntimeSubscriptionSampleDue,
    RuntimeIntentsReady,
    OxideImportIntentsReady,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(in crate::workspace) enum PluginSubscriptionSample {
    Layout,
    Sessions,
    SavedForwards,
    Transfers,
    Profiler,
    Ide,
    Ai,
    EventLog,
}

/// Producer endpoints shared by one native plugin host resolver.
pub(in crate::workspace) struct PluginRuntimeRequestSenders {
    pub(in crate::workspace) confirm: delivery::ActiveDeliverySender<NativePluginConfirmRequest>,
    pub(in crate::workspace) terminal: delivery::ActiveDeliverySender<NativePluginTerminalRequest>,
    pub(in crate::workspace) sync: delivery::ActiveDeliverySender<NativePluginSyncRequest>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::workspace) enum PluginRuntimeAdapterRefresh {
    None,
    TerminalHooks,
    TerminalInputInterceptors,
    All,
}

pub(in crate::workspace) enum PluginRuntimeIntent {
    DiscoveryInstanceInvalidated(String),
    PreparePush {
        resolver: tokio::sync::oneshot::Sender<plugin_runtime::NativeHostApiResolver>,
    },
    ApplyEffects {
        plugin_id: String,
        audit_context: Option<oxideterm_audit::AuditContext>,
        source_action_authority: Option<tokio_util::sync::CancellationToken>,
        effects: Vec<plugin_runtime::PluginOutboundEffect>,
        refresh: PluginRuntimeAdapterRefresh,
    },
    StateChanged,
}

pub(in crate::workspace) enum PluginOxideImportIntent {
    Progress {
        plugin_id: Arc<str>,
        registration_id: Arc<str>,
        value: serde_json::Value,
    },
    Complete {
        plugin_id: Arc<str>,
        progress_registration_id: Option<Arc<str>>,
        request_id: String,
        result: Result<NativePluginOxideImportCoreResult, ()>,
        options: NativePluginOxidePostImportOptions,
        response_tx: std::sync::mpsc::Sender<plugin_runtime::PluginResponse>,
    },
}

struct PluginOxideImportContext {
    plugin_id: Arc<str>,
    progress_registration_id: Option<Arc<str>>,
    request_id: String,
    options: NativePluginOxidePostImportOptions,
    response_tx: std::sync::mpsc::Sender<plugin_runtime::PluginResponse>,
}

pub(in crate::workspace) const NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC: &str =
    "native_plugin_runtime_failure";

fn native_plugin_runtime_failure_message(error: plugin_runtime::PluginError) -> String {
    let plugin_runtime::PluginError {
        code,
        message,
        recoverable: _,
    } = error;
    // Runtime text is plugin-controlled and may echo request data. Keep only
    // known host codes and erase the raw text at the delivery boundary.
    let _sensitive_message = Zeroizing::new(message);
    if code == plugin_runtime::WASM_RUNTIME_UNAVAILABLE_CODE {
        code
    } else {
        NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC.to_string()
    }
}

fn plugin_workspace_released_response(request_id: String) -> plugin_runtime::PluginResponse {
    plugin_runtime::PluginResponse::error(
        request_id,
        plugin_runtime::PluginError::runtime(
            NATIVE_PLUGIN_WORKSPACE_RELEASED_CODE,
            "Plugin workspace is shutting down",
        ),
    )
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RuntimeStop {
    Disabled,
    Failure,
}

/// Owns plugin workers and reliable delivery independently from plugin page visibility.
pub(in crate::workspace) struct PluginWorkspaceEntity {
    discovery_instances: discovery::DiscoveryInstances,
    discovery_lifetimes: HashMap<String, tokio_util::sync::CancellationToken>,
    discovery_catalog_changed: bool,
    pub(in crate::workspace) connections: super::plugin_connections::PluginConnections,
    task_runtime: Arc<tokio::runtime::Runtime>,
    registry: Arc<plugin_host::NativePluginRegistry>,
    security_key_provider: Option<Arc<oxideterm_ssh::SecurityKeyProvider>>,
    #[cfg(windows)]
    x11_runtime: oxideterm_ssh::WindowsX11Runtime,
    #[cfg(windows)]
    x11_reapers: Vec<std::thread::JoinHandle<()>>,
    runtime_hosts: plugin_runtime::NativePluginRuntimeHosts,
    runtime_delivery_tx: delivery::ActiveDeliverySender<NativePluginRuntimeDelivery>,
    runtime_delivery_rx: std::sync::mpsc::Receiver<NativePluginRuntimeDelivery>,
    runtime_intents: VecDeque<PluginRuntimeIntent>,
    active_runtime_plugin_ids: HashSet<String>,
    runtime_generations: HashMap<String, u64>,
    // Mode-gated plugins never start with the supervisor bootstrap; they
    // activate on demand from their feature surface. Feature code registers
    // ids via `defer_bootstrap_activation`, keeping this entity independent
    // of any specific plugin module.
    bootstrap_deferred_plugin_ids: HashSet<String>,
    owned_tasks: Arc<Mutex<HashMap<u64, Option<tokio::task::AbortHandle>>>>,
    next_owned_task_id: AtomicU64,
    release_shutdown_started: bool,
    #[cfg(test)]
    release_shutdown_invocations: Option<Arc<AtomicUsize>>,
    #[cfg(test)]
    release_shutdown_targets: Option<Arc<AtomicUsize>>,
    manager_state: plugin_manager::NativePluginManagerState,
    catalog_history_cancellation: Option<tokio_util::sync::CancellationToken>,
    ui_state: plugin_ui::NativePluginUiState,
    manager_operation_in_flight: bool,
    remote_desktop_install_pending: HashSet<String>,
    remote_desktop_removals: HashSet<String>,
    uninstall_task: Option<Task<()>>,
    compatibility_refresh_pending: bool,
    manager_delivery_tx:
        delivery::ActiveDeliverySender<plugin_manager::NativePluginManagerDelivery>,
    manager_delivery_rx: std::sync::mpsc::Receiver<plugin_manager::NativePluginManagerDelivery>,
    manager_deliveries: VecDeque<plugin_manager::NativePluginManagerDelivery>,
    runtime_request_wake: delivery::ActiveDeliveryWake,
    confirm_tx: delivery::ActiveDeliverySender<NativePluginConfirmRequest>,
    confirm_rx: std::sync::mpsc::Receiver<NativePluginConfirmRequest>,
    confirm: Option<NativePluginConfirmDialog>,
    confirm_presence: oxideterm_gpui_ui::motion::ExitPresence,
    terminal_tx: delivery::ActiveDeliverySender<NativePluginTerminalRequest>,
    terminal_rx: std::sync::mpsc::Receiver<NativePluginTerminalRequest>,
    sync_tx: delivery::ActiveDeliverySender<NativePluginSyncRequest>,
    sync_rx: std::sync::mpsc::Receiver<NativePluginSyncRequest>,
    product_ui_effects: VecDeque<NativePluginProductUiEffect>,
    oxide_import_delivery_tx: delivery::ActiveDeliverySender<NativePluginOxideImportWorkerMessage>,
    oxide_import_delivery_rx: std::sync::mpsc::Receiver<NativePluginOxideImportWorkerMessage>,
    oxide_import_contexts: HashMap<u64, PluginOxideImportContext>,
    oxide_import_intents: VecDeque<PluginOxideImportIntent>,
    next_oxide_import_id: u64,
    runtime_services_started: bool,
    subscription_samples: Vec<PluginSubscriptionSample>,
    subscription_snapshots: HashMap<PluginSubscriptionSample, serde_json::Value>,
    subscription_wake: delivery::ActiveDeliveryWake,
    subscription_sampler_generation: u64,
    subscription_sampler_running: bool,
    subscription_sampler_task: Option<Task<()>>,
    transfer_progress_last_emitted: Option<Instant>,
    runtime_profiler_last_emitted: Option<Instant>,
    event_log_last_id: u64,
    // Workspace-owned hook for feature-scoped per-plugin cleanup (e.g. BLE
    // notification routes). Set via `set_plugin_deactivation_sink`; the entity
    // itself never inspects the payload beyond the plugin id.
    plugin_deactivation_sink: Option<tokio::sync::mpsc::UnboundedSender<String>>,
}

impl PluginWorkspaceEntity {
    pub(in crate::workspace) fn new(
        task_runtime: Arc<tokio::runtime::Runtime>,
        registry: plugin_host::NativePluginRegistry,
        cx: &mut Context<Self>,
    ) -> Self {
        let (runtime_delivery_tx, runtime_delivery_rx) = delivery::ActiveDeliverySender::channel();
        let (manager_delivery_tx, manager_delivery_rx) = delivery::ActiveDeliverySender::channel();
        let runtime_request_wake = delivery::ActiveDeliveryWake::default();
        let (confirm_tx, confirm_rx) =
            delivery::ActiveDeliverySender::channel_with_wake(runtime_request_wake.clone());
        let (terminal_tx, terminal_rx) =
            delivery::ActiveDeliverySender::channel_with_wake(runtime_request_wake.clone());
        let (sync_tx, sync_rx) =
            delivery::ActiveDeliverySender::channel_with_wake(runtime_request_wake.clone());
        let (oxide_import_delivery_tx, oxide_import_delivery_rx) =
            delivery::ActiveDeliverySender::channel();
        let entity = Self {
            discovery_instances: Default::default(),
            discovery_lifetimes: HashMap::new(),
            discovery_catalog_changed: false,
            connections: Default::default(),
            task_runtime,
            registry: Arc::new(registry),
            security_key_provider: None,
            #[cfg(windows)]
            x11_runtime: Default::default(),
            #[cfg(windows)]
            x11_reapers: Vec::new(),
            runtime_hosts: Default::default(),
            runtime_delivery_tx,
            runtime_delivery_rx,
            runtime_intents: VecDeque::new(),
            active_runtime_plugin_ids: HashSet::new(),
            runtime_generations: HashMap::new(),
            bootstrap_deferred_plugin_ids: HashSet::new(),
            owned_tasks: Arc::new(Mutex::new(HashMap::new())),
            next_owned_task_id: AtomicU64::new(1),
            release_shutdown_started: false,
            #[cfg(test)]
            release_shutdown_invocations: None,
            #[cfg(test)]
            release_shutdown_targets: None,
            manager_state: plugin_manager::NativePluginManagerState::new(),
            catalog_history_cancellation: None,
            ui_state: plugin_ui::NativePluginUiState::default(),
            manager_operation_in_flight: false,
            remote_desktop_install_pending: HashSet::new(),
            remote_desktop_removals: HashSet::new(),
            uninstall_task: None,
            compatibility_refresh_pending: false,
            manager_delivery_tx,
            manager_delivery_rx,
            manager_deliveries: VecDeque::new(),
            runtime_request_wake,
            confirm_tx,
            confirm_rx,
            confirm: None,
            confirm_presence: oxideterm_gpui_ui::motion::ExitPresence::visible(),
            terminal_tx,
            terminal_rx,
            sync_tx,
            sync_rx,
            product_ui_effects: VecDeque::new(),
            oxide_import_delivery_tx,
            oxide_import_delivery_rx,
            oxide_import_contexts: HashMap::new(),
            oxide_import_intents: VecDeque::new(),
            next_oxide_import_id: 1,
            runtime_services_started: false,
            subscription_samples: Vec::new(),
            subscription_snapshots: HashMap::new(),
            subscription_wake: delivery::ActiveDeliveryWake::default(),
            subscription_sampler_generation: 0,
            subscription_sampler_running: false,
            subscription_sampler_task: None,
            transfer_progress_last_emitted: None,
            runtime_profiler_last_emitted: None,
            event_log_last_id: 0,
            plugin_deactivation_sink: None,
        };
        entity.schedule_runtime_delivery(cx);
        entity.schedule_runtime_pushes(
            entity.runtime_hosts.shared(),
            tokio_util::sync::CancellationToken::new(),
        );
        entity.schedule_manager_delivery(cx);
        entity.schedule_runtime_request_delivery(cx);
        entity.schedule_oxide_import_delivery(cx);
        entity.schedule_release_shutdown(cx);
        entity.sync_language_plugins(cx);
        entity.sync_remote_agent_plugins();
        entity
    }

    pub(in crate::workspace) fn manager_operation_in_flight(&self) -> bool {
        self.manager_operation_in_flight
            || self.manager_state.active_install.is_some()
            || !self.remote_desktop_removals.is_empty()
    }

    pub(in crate::workspace) fn take_next_package_install(
        &mut self,
    ) -> Option<plugin_manager::NativePluginInstallRequest> {
        if self.release_shutdown_started
            || self.manager_operation_in_flight()
            || self.manager_state.pending_overwrite.is_some()
        {
            return None;
        }
        self.manager_state.install_queue.pop_front()
    }

    pub(in crate::workspace) fn plugin_change_in_flight(&self, id: &str) -> bool {
        self.manager_state.install_pending(Some(id))
            || self
                .manager_state
                .active_install
                .as_ref()
                .is_some_and(|active| active.expected_id.is_none())
            || !self.remote_desktop_removals.is_empty()
    }

    fn mark_package_install(&mut self, expected_id: Option<&str>) {
        let name = expected_id.and_then(|id| {
            self.manager_state
                .marketplace_entries
                .iter()
                .find(|entry| entry.id == id)
                .map(|entry| entry.name.clone())
                .or_else(|| {
                    self.registry
                        .plugins()
                        .iter()
                        .find(|plugin| plugin.manifest.id == id)
                        .map(|plugin| plugin.manifest.name.clone())
                })
        });
        self.manager_state.active_install = Some(plugin_manager::NativePluginInstallTarget {
            expected_id: expected_id.map(str::to_owned),
            name,
        });
    }

    pub(in crate::workspace) fn manager_state(&self) -> &plugin_manager::NativePluginManagerState {
        &self.manager_state
    }

    pub(in crate::workspace) fn manager_state_mut(
        &mut self,
    ) -> &mut plugin_manager::NativePluginManagerState {
        &mut self.manager_state
    }

    pub(in crate::workspace) fn ui_state(&self) -> &plugin_ui::NativePluginUiState {
        &self.ui_state
    }

    pub(in crate::workspace) fn ui_state_mut(&mut self) -> &mut plugin_ui::NativePluginUiState {
        &mut self.ui_state
    }

    pub(in crate::workspace) fn select_sidebar_panel(
        &mut self,
        selection: plugin_ui::NativePluginSidebarPanelSelection,
    ) {
        let previous = self.manager_state.active_sidebar_panel.replace(selection);
        if let Some(previous) = previous
            && self.manager_state.active_sidebar_panel.as_ref() != Some(&previous)
        {
            self.ui_state
                .remove_surface(&previous.plugin_id, "sidebarPanel", &previous.panel_id);
        }
    }

    pub(in crate::workspace) fn registry(&self) -> &plugin_host::NativePluginRegistry {
        &self.registry
    }

    pub(in crate::workspace) fn registry_mut(&mut self) -> &mut plugin_host::NativePluginRegistry {
        Arc::make_mut(&mut self.registry)
    }

    pub(in crate::workspace) fn registry_snapshot(&self) -> Arc<plugin_host::NativePluginRegistry> {
        Arc::clone(&self.registry)
    }

    pub(in crate::workspace) fn acp_agents(&self) -> Vec<plugin_host::NativePluginAcpAgent> {
        if self.compatibility_refresh_pending || self.release_shutdown_started {
            Vec::new()
        } else {
            self.registry.acp_agents()
        }
    }

    pub(in crate::workspace) fn mosh_executable(&self) -> Option<PathBuf> {
        if self.compatibility_refresh_pending
            || self.release_shutdown_started
            || self
                .remote_desktop_install_pending
                .contains("com.oxideterm.terminal.mosh")
            || self
                .remote_desktop_removals
                .contains("com.oxideterm.terminal.mosh")
        {
            None
        } else {
            self.registry.mosh_executable()
        }
    }

    pub(in crate::workspace) fn et_executable(&self) -> Option<PathBuf> {
        if self.compatibility_refresh_pending
            || self.release_shutdown_started
            || self
                .remote_desktop_install_pending
                .contains("com.oxideterm.terminal.et")
            || self
                .remote_desktop_removals
                .contains("com.oxideterm.terminal.et")
        {
            None
        } else {
            self.registry.et_executable()
        }
    }

    pub(in crate::workspace) fn x11_vcxsrv_available(&self) -> bool {
        #[cfg(windows)]
        {
            let id = plugin_host::NativePluginRegistry::VCXSRV_ID;
            if self.compatibility_refresh_pending
                || self.release_shutdown_started
                || self.remote_desktop_install_pending.contains(id)
                || self.remote_desktop_removals.contains(id)
            {
                return false;
            }
            self.registry.vcxsrv_executable().is_some()
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    #[cfg(windows)]
    pub(in crate::workspace) fn bind_x11_runtime(
        &mut self,
        runtime: oxideterm_ssh::WindowsX11Runtime,
    ) {
        self.x11_runtime = runtime;
        self.sync_x11_runtime();
    }

    #[cfg(windows)]
    fn sync_x11_runtime(&mut self) {
        let id = plugin_host::NativePluginRegistry::VCXSRV_ID;
        if self.release_shutdown_started
            || self.remote_desktop_install_pending.contains(id)
            || self.remote_desktop_removals.contains(id)
        {
            return;
        }
        self.x11_reapers.retain(|worker| !worker.is_finished());
        self.x11_reapers.extend(
            self.x11_runtime
                .configure(self.registry.vcxsrv_executable()),
        );
    }

    #[cfg(windows)]
    fn retire_x11_for_change(
        &mut self,
        id: Option<&str>,
        mut workers: Vec<std::thread::JoinHandle<()>>,
    ) -> Vec<std::thread::JoinHandle<()>> {
        let provider = plugin_host::NativePluginRegistry::VCXSRV_ID;
        if id.is_none_or(|id| id == provider) {
            // A disable immediately followed by uninstall must wait for the same child.
            workers.append(&mut self.x11_reapers);
            workers.extend(self.x11_runtime.configure(None));
        }
        workers
    }

    pub(in crate::workspace) fn security_key_provider(
        &mut self,
    ) -> Option<Arc<oxideterm_ssh::SecurityKeyProvider>> {
        if self.compatibility_refresh_pending
            || self.release_shutdown_started
            || self
                .manager_state
                .active_install
                .as_ref()
                .is_some_and(|active| {
                    active
                        .expected_id
                        .as_deref()
                        .is_none_or(|id| id == oxideterm_ssh::SECURITY_KEY_PLUGIN_ID)
                })
            || self
                .remote_desktop_install_pending
                .contains(oxideterm_ssh::SECURITY_KEY_PLUGIN_ID)
            || self
                .remote_desktop_removals
                .contains(oxideterm_ssh::SECURITY_KEY_PLUGIN_ID)
        {
            return None;
        }
        let executable = self.registry.security_key_executable()?;
        let provider = self
            .security_key_provider
            .get_or_insert_with(|| oxideterm_ssh::SecurityKeyProvider::new(executable));
        Some(Arc::clone(provider))
    }

    pub(in crate::workspace) fn retire_security_key(
        &mut self,
        plugin_id: Option<&str>,
    ) -> Option<std::thread::JoinHandle<()>> {
        if plugin_id.is_some_and(|id| id != oxideterm_ssh::SECURITY_KEY_PLUGIN_ID) {
            return None;
        }
        self.security_key_provider
            .take()
            .map(|provider| provider.retire())
    }

    pub(in crate::workspace) fn remote_desktop_providers(
        &self,
    ) -> Vec<oxideterm_remote_desktop::RemoteDesktopProviderManifest> {
        if self.compatibility_refresh_pending || self.release_shutdown_started {
            Vec::new()
        } else {
            self.registry
                .remote_desktop_providers()
                .into_iter()
                .filter(|provider| {
                    !self.remote_desktop_install_pending.contains(&provider.id)
                        && !self.remote_desktop_removals.contains(&provider.id)
                })
                .collect()
        }
    }

    #[cfg(test)]
    pub(in crate::workspace) fn remote_desktop_plugin_enabled(
        &self,
        protocol: oxideterm_remote_desktop::RemoteDesktopProtocol,
    ) -> bool {
        self.remote_desktop_plugin_capabilities(protocol).is_some()
    }

    pub(in crate::workspace) fn installed_remote_desktop_plugin_id(
        &self,
        protocol: oxideterm_remote_desktop::RemoteDesktopProtocol,
    ) -> Option<&str> {
        self.registry
            .installed_remote_desktop_plugin(protocol)
            .map(|plugin| plugin.manifest.id.as_str())
    }

    pub(in crate::workspace) fn remote_desktop_plugin_status(
        &self,
        protocol: oxideterm_remote_desktop::RemoteDesktopProtocol,
    ) -> oxideterm_gpui_connections::views::RemoteDesktopPluginStatus {
        use oxideterm_gpui_connections::views::RemoteDesktopPluginStatus;

        if self.remote_desktop_plugin_capabilities(protocol).is_some() {
            return RemoteDesktopPluginStatus::Ready;
        }
        let Some(plugin) = self.registry.installed_remote_desktop_plugin(protocol) else {
            return RemoteDesktopPluginStatus::NotInstalled;
        };
        if self.compatibility_refresh_pending
            || self.release_shutdown_started
            || self
                .remote_desktop_install_pending
                .contains(&plugin.manifest.id)
            || self.remote_desktop_removals.contains(&plugin.manifest.id)
        {
            return RemoteDesktopPluginStatus::Unavailable;
        }
        if plugin.state == plugin_host::NativePluginState::Disabled {
            RemoteDesktopPluginStatus::Disabled
        } else {
            RemoteDesktopPluginStatus::Unavailable
        }
    }

    pub(in crate::workspace) fn remote_desktop_plugin_capabilities(
        &self,
        protocol: oxideterm_remote_desktop::RemoteDesktopProtocol,
    ) -> Option<&oxideterm_remote_desktop::RemoteDesktopProviderCapabilities> {
        if self.compatibility_refresh_pending || self.release_shutdown_started {
            return None;
        }
        self.registry
            .enabled_remote_desktop_plugins(protocol)
            .find_map(|(id, capabilities)| {
                (!self.remote_desktop_install_pending.contains(id)
                    && !self.remote_desktop_removals.contains(id))
                .then_some(capabilities)
            })
    }

    pub(in crate::workspace) fn replace_registry(
        &mut self,
        mut registry: plugin_host::NativePluginRegistry,
        cx: &mut gpui::App,
    ) {
        registry.preserve_unchanged_runtimes(&self.registry);
        let old_security_key = self
            .registry
            .plugins()
            .iter()
            .find(|plugin| plugin.manifest.id == oxideterm_ssh::SECURITY_KEY_PLUGIN_ID);
        let new_security_key = registry
            .plugins()
            .iter()
            .find(|plugin| plugin.manifest.id == oxideterm_ssh::SECURITY_KEY_PLUGIN_ID);
        if old_security_key.map(|plugin| (&plugin.manifest, plugin.state))
            != new_security_key.map(|plugin| (&plugin.manifest, plugin.state))
        {
            self.retire_security_key(None);
        }
        let enabled_runtime_plugin_ids = registry
            .plugins()
            .iter()
            .filter(|plugin| {
                matches!(
                    plugin.state,
                    plugin_host::NativePluginState::ReadyProcess
                        | plugin_host::NativePluginState::ReadyWasm
                        | plugin_host::NativePluginState::Loading
                        | plugin_host::NativePluginState::Active
                )
            })
            .map(|plugin| plugin.manifest.id.as_str())
            .collect::<HashSet<_>>();
        let stale_runtime_plugin_ids = self
            .active_runtime_plugin_ids
            .iter()
            .filter(|plugin_id| !enabled_runtime_plugin_ids.contains(plugin_id.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        self.registry = Arc::new(registry);
        #[cfg(windows)]
        self.sync_x11_runtime();
        self.sync_language_plugins(cx);
        self.sync_remote_agent_plugins();
        for plugin_id in stale_runtime_plugin_ids {
            self.start_runtime_deactivation(plugin_id, RuntimeStop::Disabled);
        }
        self.runtime_hosts.retain_installed(
            self.registry
                .plugins()
                .iter()
                .map(|plugin| plugin.manifest.id.as_str()),
        );
    }

    pub(in crate::workspace) fn set_plugin_enabled(
        &mut self,
        plugin_id: &str,
        enabled: bool,
        cx: &mut gpui::App,
    ) -> Result<(), String> {
        let audit = plugin_management_audit(Some(plugin_id), "plugin_enabled_change");
        let result = self.registry_mut().set_plugin_enabled(plugin_id, enabled);
        match &result {
            Ok(()) => tracing::info!(plugin_id, enabled, "updated plugin enabled state"),
            Err(error) => {
                tracing::warn!(plugin_id, enabled, error = %error, "failed to update plugin enabled state")
            }
        }
        if result.is_ok() {
            self.sync_language_plugins(cx);
            self.sync_remote_agent_plugins();
        }
        if result.is_ok() && !enabled {
            self.retire_security_key(Some(plugin_id));
            self.start_runtime_deactivation(plugin_id.to_string(), RuntimeStop::Disabled);
        }
        #[cfg(windows)]
        if result.is_ok() && plugin_id == plugin_host::NativePluginRegistry::VCXSRV_ID {
            self.sync_x11_runtime();
        }
        audit.finish(
            if result.is_ok() {
                oxideterm_audit::AuditOutcome::Succeeded
            } else {
                oxideterm_audit::AuditOutcome::Failed
            },
            oxideterm_audit::AuditEvidence::Protocol,
            None,
            None,
        );
        result
    }

    pub(in crate::workspace) fn begin_remote_desktop_removal(&mut self, plugin_id: &str) {
        self.remote_desktop_removals.insert(plugin_id.to_string());
    }

    pub(in crate::workspace) fn start_plugin_uninstall(
        &mut self,
        plugin_id: String,
        remove_storage: bool,
        workers: Vec<std::thread::JoinHandle<()>>,
        cx: &mut Context<Self>,
    ) -> tokio::sync::oneshot::Receiver<Result<(), String>> {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        // The plugin entity survives window handoff and owns file replacement.
        #[cfg(windows)]
        let workers = self.retire_x11_for_change(Some(&plugin_id), workers);
        self.uninstall_task = Some(cx.spawn(async move |plugins, cx| {
            cx.background_executor()
                .spawn(async move {
                    for worker in workers {
                        let _ = worker.join();
                    }
                })
                .await;
            let result = plugins
                .update(cx, |plugins, cx| {
                    let result = plugins.uninstall_plugin(&plugin_id, remove_storage, cx);
                    cx.notify();
                    result
                })
                .unwrap_or_else(|_| Err(NATIVE_PLUGIN_WORKSPACE_RELEASED_CODE.to_string()));
            let _ = sender.send(result);
        }));
        receiver
    }

    pub(in crate::workspace) fn uninstall_plugin(
        &mut self,
        plugin_id: &str,
        remove_storage: bool,
        cx: &mut gpui::App,
    ) -> Result<(), String> {
        let audit = plugin_management_audit(Some(plugin_id), "plugin_uninstall");
        let result = self
            .registry_mut()
            .uninstall_plugin(plugin_id, remove_storage);
        match &result {
            Ok(()) => tracing::info!(plugin_id, remove_storage, "uninstalled plugin"),
            Err(error) => {
                tracing::warn!(plugin_id, remove_storage, error = %error, "failed to uninstall plugin")
            }
        }
        self.remote_desktop_removals.remove(plugin_id);
        #[cfg(windows)]
        self.sync_x11_runtime();
        if result.is_ok() {
            self.sync_language_plugins(cx);
            self.sync_remote_agent_plugins();
            self.start_runtime_deactivation(plugin_id.to_string(), RuntimeStop::Disabled);
        }
        audit.finish(
            if result.is_ok() {
                oxideterm_audit::AuditOutcome::Succeeded
            } else {
                oxideterm_audit::AuditOutcome::Failed
            },
            oxideterm_audit::AuditEvidence::Protocol,
            None,
            None,
        );
        result
    }

    fn sync_remote_agent_plugins(&self) {
        let mut installed = self
            .registry
            .plugins()
            .iter()
            .filter(|plugin| {
                matches!(
                    plugin.state,
                    plugin_host::NativePluginState::ReadyManifestOnly
                )
            })
            .collect::<Vec<_>>();
        installed.sort_by(|left, right| left.manifest.id.cmp(&right.manifest.id));

        let mut binaries = Vec::new();
        for plugin in installed {
            let Some(remote_agents) = plugin
                .manifest
                .contributes
                .as_ref()
                .and_then(|contributes| contributes.remote_agents.as_ref())
            else {
                continue;
            };
            let Ok(install_root) = plugin.install_dir.canonicalize() else {
                continue;
            };
            let mut targets = remote_agents.targets.iter().collect::<Vec<_>>();
            targets.sort_by(|left, right| left.0.cmp(right.0));
            for (target, entry) in targets {
                let candidate = plugin.install_dir.join(&entry.path);
                let Ok(canonical_candidate) = candidate.canonicalize() else {
                    continue;
                };
                if !canonical_candidate.starts_with(&install_root) || !canonical_candidate.is_file()
                {
                    continue;
                }
                binaries.push(oxideterm_ide_fs::PluginRemoteAgentBinary {
                    plugin_id: plugin.manifest.id.clone(),
                    target: target.clone(),
                    compatibility_version: remote_agents.compatibility_version,
                    path: canonical_candidate,
                    sha256: entry.sha256.clone(),
                });
            }
        }
        oxideterm_ide_fs::set_plugin_remote_agents(binaries);
    }

    fn sync_language_plugins(&self, cx: &mut gpui::App) {
        let mut installed = self.registry.plugins().iter().collect::<Vec<_>>();
        installed.sort_by(|left, right| {
            let ready = |plugin: &plugin_host::NativePluginInfo| {
                matches!(
                    plugin.state,
                    plugin_host::NativePluginState::ReadyManifestOnly
                )
            };
            ready(right)
                .cmp(&ready(left))
                .then_with(|| left.manifest.id.cmp(&right.manifest.id))
        });
        let sources = installed
            .iter()
            .filter(|plugin| {
                matches!(
                    plugin.state,
                    plugin_host::NativePluginState::ReadyManifestOnly
                )
            })
            .filter_map(|plugin| {
                let language = plugin.manifest.contributes.as_ref()?.language.as_ref()?;
                let id =
                    oxideterm_editor_syntax::LanguageId::from_plugin_key(&language.definition.id)?;
                Some(oxideterm_editor_syntax::PluginGrammarSource {
                    language: id,
                    grammar_name: language
                        .definition
                        .grammar_name
                        .clone()
                        .unwrap_or_else(|| language.definition.id.clone()),
                    parser: plugin
                        .install_dir
                        .join(&plugin.manifest.runtime.as_ref()?.entry),
                    highlights: plugin.install_dir.join(&language.highlights),
                    parser_sha256: language.parser_sha256.clone(),
                    highlights_sha256: language.highlights_sha256.clone(),
                    injections: language
                        .injections
                        .iter()
                        .map(
                            |injection| oxideterm_editor_syntax::PluginGrammarInjectionSource {
                                query: plugin.install_dir.join(&injection.query),
                                query_sha256: injection.query_sha256.clone(),
                                grammar: Box::new(oxideterm_editor_syntax::PluginGrammarSource {
                                    language: oxideterm_editor_syntax::LanguageId::from_plugin_key(
                                        &injection.id,
                                    )
                                    .expect("validated embedded language"),
                                    grammar_name: injection
                                        .grammar_name
                                        .clone()
                                        .unwrap_or_else(|| injection.id.clone()),
                                    parser: plugin.install_dir.join(&injection.parser),
                                    highlights: plugin.install_dir.join(&injection.highlights),
                                    parser_sha256: injection.parser_sha256.clone(),
                                    highlights_sha256: injection.highlights_sha256.clone(),
                                    injections: Vec::new(),
                                }),
                            },
                        )
                        .collect(),
                })
            })
            .collect();
        let mut definitions = installed
            .iter()
            .filter_map(|plugin| {
                let definition = &plugin
                    .manifest
                    .contributes
                    .as_ref()?
                    .language
                    .as_ref()?
                    .definition;
                Some(oxideterm_gpui_editor::EditorLanguageDefinition {
                    plugin_id: plugin.manifest.id.clone(),
                    definition: definition.clone(),
                })
            })
            .collect::<Vec<_>>();
        let catalog = self
            .registry
            .catalog_languages()
            .iter()
            .map(|(plugin_id, definition)| (plugin_id.clone(), definition.clone()));
        let loaded = self
            .manager_state
            .marketplace_entries
            .iter()
            .filter(|entry| {
                plugin_host::NativePluginRegistry::registry_entry_supports_current_version(entry)
            })
            .filter_map(|entry| {
                entry
                    .language
                    .clone()
                    .map(|definition| (entry.id.clone(), definition))
            });
        definitions.extend(loaded.chain(catalog).map(|(plugin_id, definition)| {
            oxideterm_gpui_editor::EditorLanguageDefinition {
                plugin_id,
                definition,
            }
        }));
        let plugin_icons = installed
            .iter()
            .filter(|plugin| {
                matches!(
                    plugin.state,
                    plugin_host::NativePluginState::ReadyManifestOnly
                )
            })
            .filter_map(|plugin| {
                let language = plugin.manifest.contributes.as_ref()?.language.as_ref()?;
                let icon_path = language.icon.as_deref()?;
                let icon_sha256 = language.icon_sha256.as_deref()?;
                let dark_svg = match plugin_host::load_verified_language_icon_bytes(
                    &plugin.install_dir,
                    icon_path,
                    icon_sha256,
                ) {
                    Ok(bytes) => bytes,
                    Err(error) => {
                        tracing::warn!(
                            plugin_id = %plugin.manifest.id,
                            icon = icon_path,
                            error = %error,
                            "Skipping unverified language plugin icon"
                        );
                        return None;
                    }
                };
                let light_svg = match (
                    language.icon_light.as_deref(),
                    language.icon_light_sha256.as_deref(),
                ) {
                    (Some(light_path), Some(light_sha256)) => {
                        match plugin_host::load_verified_language_icon_bytes(
                            &plugin.install_dir,
                            light_path,
                            light_sha256,
                        ) {
                            Ok(bytes) => Some(bytes),
                            Err(error) => {
                                tracing::warn!(
                                    plugin_id = %plugin.manifest.id,
                                    icon = light_path,
                                    error = %error,
                                    "Skipping unverified language plugin light icon"
                                );
                                None
                            }
                        }
                    }
                    _ => None,
                };
                Some(oxideterm_gpui_ui::file_icons::PluginFileIconRegistration {
                    plugin_id: plugin.manifest.id.clone(),
                    extensions: language.definition.extensions.clone(),
                    file_names: language.definition.file_names.clone(),
                    dark_svg,
                    light_svg,
                })
            })
            .collect();
        let icons_changed = oxideterm_gpui_ui::file_icons::set_plugin_file_icons(plugin_icons);
        oxideterm_gpui_editor::EditorLanguagePlugins::update_languages(sources, definitions, cx);
        if icons_changed {
            cx.refresh_windows();
        }
    }

    pub(in crate::workspace) fn set_plugin_setting_value(
        &mut self,
        plugin_id: &str,
        setting_id: &str,
        value: serde_json::Value,
    ) -> Result<(), String> {
        // AI-provided settings must remain on the declared non-secret settings
        // path; plugin-scoped secrets have a separate user-approved host API.
        if oxideterm_ai::sanitize_json_for_ai(&value) != value {
            return Err("Secret-like plugin settings must be entered by the user.".to_string());
        }
        self.registry_mut()
            .set_plugin_setting_value(plugin_id, setting_id, value)
    }

    pub(in crate::workspace) fn runtime_hosts(&self) -> &plugin_runtime::NativePluginRuntimeHosts {
        &self.runtime_hosts
    }

    fn spawn_owned_task<F>(&self, future: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let task_id = self.next_owned_task_id.fetch_add(1, Ordering::Relaxed);
        {
            let mut tasks = self
                .owned_tasks
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            tasks.insert(task_id, None);
        }
        let owned_tasks = Arc::clone(&self.owned_tasks);
        let task = self.task_runtime.spawn(async move {
            future.await;
            owned_tasks
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .remove(&task_id);
        });
        let abort_handle = task.abort_handle();
        let mut tasks = self
            .owned_tasks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(handle) = tasks.get_mut(&task_id) {
            *handle = Some(abort_handle);
        }
    }

    /// Registers a mode-gated plugin that must not start with the supervisor
    /// bootstrap. The feature surface owns activation and calls this before
    /// `start_runtime_bootstrap` runs.
    pub(in crate::workspace) fn defer_bootstrap_activation(&mut self, plugin_id: String) {
        self.bootstrap_deferred_plugin_ids.insert(plugin_id);
    }

    pub(in crate::workspace) fn start_runtime_bootstrap(
        &mut self,
        host_api_resolver: plugin_runtime::NativeHostApiResolver,
    ) -> bool {
        if self.release_shutdown_started || self.compatibility_refresh_pending {
            return false;
        }
        let process_plans = self
            .registry
            .process_activation_plans()
            .into_iter()
            .filter(|plan| !self.bootstrap_deferred_plugin_ids.contains(&plan.plugin_id))
            .collect::<Vec<_>>();
        let wasm_plans = self.registry.wasm_activation_plans();
        if process_plans.is_empty() && wasm_plans.is_empty() {
            return false;
        }
        self.start_runtime_services();
        for plan in &process_plans {
            self.runtime_hosts.prepare_process(&plan.manifest);
            let _ = self.registry_mut().mark_runtime_loading(&plan.plugin_id);
        }
        for plan in &wasm_plans {
            let _ = self.registry_mut().mark_runtime_loading(&plan.plugin_id);
        }

        let hosts = self.runtime_hosts.clone();
        let delivery_tx = self.runtime_delivery_tx.clone();
        self.spawn_owned_task(async move {
            // Preserve deterministic activation order across process and WASM runtimes.
            for plan in process_plans {
                let plugin_id = plan.plugin_id.clone();
                let host = hosts.for_plugin(&plugin_id);
                let mut host = host.lock().await;
                host.set_host_api_resolver(host_api_resolver.clone());
                let result = match super::plugin_lifecycle::native_plugin_permissions(
                    &plan.manifest,
                    true,
                ) {
                    Ok(permissions) => {
                        host.activate_process_plugin(
                            plan.manifest,
                            plan.install_dir,
                            plan.entry,
                            permissions,
                            NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
                        )
                        .await
                    }
                    Err(error) => Err(error),
                };
                if delivery_tx
                    .send(NativePluginRuntimeDelivery::Activation { plugin_id, result })
                    .is_err()
                {
                    return;
                }
            }
            let shared = hosts.shared();
            let mut host = shared.lock().await;
            host.set_host_api_resolver(host_api_resolver);
            for plan in wasm_plans {
                let plugin_id = plan.plugin_id.clone();
                let result =
                    match super::plugin_lifecycle::native_plugin_permissions(&plan.manifest, false)
                    {
                        Ok(permissions) => {
                            host.activate_wasm_plugin(
                                plan.manifest,
                                plan.install_dir,
                                plan.entry,
                                permissions,
                                NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
                            )
                            .await
                        }
                        Err(error) => Err(error),
                    };
                if delivery_tx
                    .send(NativePluginRuntimeDelivery::Activation { plugin_id, result })
                    .is_err()
                {
                    return;
                }
            }
        });
        true
    }

    pub(in crate::workspace) fn start_runtime_command(
        &self,
        plugin_id: String,
        command: String,
        host_api_resolver: plugin_runtime::NativeHostApiResolver,
    ) {
        self.start_runtime_command_with_arguments(
            plugin_id,
            command,
            serde_json::Value::Null,
            host_api_resolver,
        );
    }

    pub(in crate::workspace) fn start_connection_open(
        &self,
        plugin_id: String,
        instance_id: String,
        arguments: serde_json::Value,
        cancel: tokio_util::sync::CancellationToken,
        resolver: plugin_runtime::NativeHostApiResolver,
    ) {
        let mut arguments = arguments;
        let Some(generation) = self.runtime_generations.get(&plugin_id).copied() else {
            oxideterm_plugin_protocol::zeroize_json_value(&mut arguments);
            return;
        };
        let host = self.runtime_hosts.for_plugin(&plugin_id);
        let delivery = self.runtime_delivery_tx.clone();
        // The owned task and protocol request erase credentials even when activation is retired.
        let encoded =
            Zeroizing::new(serde_json::to_string(&arguments).expect("JSON value serializes"));
        oxideterm_plugin_protocol::zeroize_json_value(&mut arguments);
        self.spawn_owned_task(async move {
            let mut host = tokio::select! {
                _ = cancel.cancelled() => return,
                host = host.lock() => host,
            };
            if cancel.is_cancelled() || host.process_generation(&plugin_id) != Some(generation) { return; }
            host.set_host_api_resolver(resolver);
            let arguments = serde_json::from_str(&encoded).expect("host serialized JSON");
            drop(encoded);
            let result = host.dispatch_command(&plugin_id, "connection.open".into(), arguments, NATIVE_PLUGIN_LIFECYCLE_TIMEOUT).await;
            if result.is_err() {
                // A timed-out stream cannot safely correlate later responses.
                let _ = host.deactivate_plugin(&plugin_id).await;
            } else if cancel.is_cancelled() {
                let close = host.dispatch_command(&plugin_id, "connection.close".into(), serde_json::json!({"instanceId":instance_id}), NATIVE_PLUGIN_LIFECYCLE_TIMEOUT).await;
                host.dispose_connection_views(&plugin_id, &instance_id);
                if !matches!(close, Ok(ref dispatch) if matches!(dispatch.response.result, plugin_runtime::PluginResponseResult::Ok { .. })) {
                    let _ = host.deactivate_plugin(&plugin_id).await;
                }
                let _ = delivery.send(NativePluginRuntimeDelivery::ConnectionClose { plugin_id: plugin_id.clone(), generation, result: close });
            }
            let _ = delivery.send(NativePluginRuntimeDelivery::ConnectionOpen { plugin_id, instance_id, generation, result });
        });
    }

    pub(in crate::workspace) fn start_connection_close(
        &self,
        plugin_id: String,
        instance_id: String,
        resolver: plugin_runtime::NativeHostApiResolver,
    ) {
        let Some(generation) = self.runtime_generations.get(&plugin_id).copied() else {
            return;
        };
        let host = self.runtime_hosts.for_plugin(&plugin_id);
        let delivery = self.runtime_delivery_tx.clone();
        self.spawn_owned_task(async move {
            let mut host = host.lock().await;
            if host.process_generation(&plugin_id) != Some(generation) { return; }
            host.set_host_api_resolver(resolver);
            let result = host.dispatch_command(&plugin_id, "connection.close".into(), serde_json::json!({"instanceId":instance_id}), NATIVE_PLUGIN_LIFECYCLE_TIMEOUT).await;
            host.dispose_connection_views(&plugin_id, &instance_id);
            if !matches!(result, Ok(ref dispatch) if matches!(dispatch.response.result, plugin_runtime::PluginResponseResult::Ok { .. })) {
                let _ = host.deactivate_plugin(&plugin_id).await;
            }
            let _ = delivery.send(NativePluginRuntimeDelivery::ConnectionClose { plugin_id, generation, result });
        });
    }

    pub(in crate::workspace) fn start_runtime_command_with_arguments(
        &self,
        plugin_id: String,
        command: String,
        arguments: serde_json::Value,
        host_api_resolver: plugin_runtime::NativeHostApiResolver,
    ) {
        if self.release_shutdown_started {
            return;
        }
        let host = self.runtime_hosts.for_plugin(&plugin_id);
        let delivery_tx = self.runtime_delivery_tx.clone();
        let audit_context = plugin_request_audit_context(&plugin_id);
        let scoped_context = audit_context.clone();
        self.spawn_owned_task(oxideterm_audit::AuditContext::scope_optional(
            scoped_context,
            async move {
                let mut host = host.lock().await;
                host.set_host_api_resolver(host_api_resolver);
                let result = host
                    .dispatch_command(
                        &plugin_id,
                        command,
                        arguments,
                        NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
                    )
                    .await;
                let _ = delivery_tx.send(NativePluginRuntimeDelivery::CommandDispatch {
                    plugin_id,
                    audit_context,
                    result,
                });
            },
        ));
    }

    pub(in crate::workspace) fn start_runtime_event(
        &self,
        plugin_id: String,
        event: plugin_runtime::PluginEvent,
        host_api_resolver: plugin_runtime::NativeHostApiResolver,
    ) {
        if self.release_shutdown_started {
            return;
        }
        let host = self.runtime_hosts.for_plugin(&plugin_id);
        let delivery_tx = self.runtime_delivery_tx.clone();
        let audit_context = plugin_request_audit_context(&plugin_id);
        let scoped_context = audit_context.clone();
        self.spawn_owned_task(oxideterm_audit::AuditContext::scope_optional(
            scoped_context,
            async move {
                let mut host = host.lock().await;
                host.set_host_api_resolver(host_api_resolver);
                let result = host
                    .dispatch_event(&plugin_id, event, NATIVE_PLUGIN_LIFECYCLE_TIMEOUT)
                    .await;
                let _ = delivery_tx.send(NativePluginRuntimeDelivery::EventDispatch {
                    plugin_id,
                    audit_context,
                    result,
                });
            },
        ));
    }

    pub(in crate::workspace) fn set_plugin_deactivation_sink(
        &mut self,
        sink: tokio::sync::mpsc::UnboundedSender<String>,
    ) {
        self.plugin_deactivation_sink = Some(sink);
    }

    /// Activates one deferred process plugin on demand. Returns false when the
    /// plugin is not an activatable process runtime (missing, disabled, or
    /// pending permission review).
    pub(in crate::workspace) fn start_runtime_plugin_activation(
        &mut self,
        plugin_id: &str,
        host_api_resolver: plugin_runtime::NativeHostApiResolver,
    ) -> bool {
        if self.release_shutdown_started {
            return false;
        }
        // Live ownership is authoritative: registry state can lag a completed
        // deactivation, so re-activation keys off the running id set plus the
        // in-flight Loading state instead of ReadyProcess.
        let already_running = self.active_runtime_plugin_ids.contains(plugin_id)
            || self.registry.plugins().iter().any(|plugin| {
                plugin.manifest.id == plugin_id
                    && plugin.state == plugin_host::NativePluginState::Loading
            });
        if already_running {
            return false;
        }
        let Some(plan) = self.registry.process_activation_plan(plugin_id) else {
            return false;
        };
        let _ = self.registry_mut().mark_runtime_loading(&plan.plugin_id);
        self.start_runtime_services();
        self.runtime_hosts.prepare_process(&plan.manifest);
        let host = self.runtime_hosts.for_plugin(plugin_id);
        let delivery_tx = self.runtime_delivery_tx.clone();
        self.spawn_owned_task(async move {
            let mut host = host.lock().await;
            host.set_host_api_resolver(host_api_resolver);
            let result =
                match super::plugin_lifecycle::native_plugin_permissions(&plan.manifest, true) {
                    Ok(permissions) => {
                        host.activate_process_plugin(
                            plan.manifest,
                            plan.install_dir,
                            plan.entry,
                            permissions,
                            NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
                        )
                        .await
                    }
                    Err(error) => Err(error),
                };
            let _ = delivery_tx.send(NativePluginRuntimeDelivery::Activation {
                plugin_id: plan.plugin_id,
                result,
            });
        });
        true
    }

    /// Stops a running plugin unconditionally (mode switch, not an error path).
    pub(in crate::workspace) fn stop_runtime_plugin(&mut self, plugin_id: &str) {
        let running = self.active_runtime_plugin_ids.contains(plugin_id)
            || self.registry.plugins().iter().any(|plugin| {
                plugin.manifest.id == plugin_id
                    && plugin.state == plugin_host::NativePluginState::Loading
            });
        if running {
            self.start_runtime_deactivation(plugin_id.to_string(), RuntimeStop::Disabled);
        }
    }

    fn start_runtime_deactivation(&mut self, plugin_id: String, stop: RuntimeStop) {
        if let Some(live) = self.discovery_lifetimes.remove(&plugin_id) {
            live.cancel();
            self.discovery_catalog_changed = true;
        }
        self.runtime_intents.extend(
            self.discovery_instances
                .retire_plugin(&plugin_id, stop)
                .into_iter()
                .map(PluginRuntimeIntent::DiscoveryInstanceInvalidated),
        );
        self.connections.stop_plugin(&plugin_id);
        if let Some(sink) = &self.plugin_deactivation_sink {
            // Cancel feature-scoped subscriptions even while the workspace is
            // releasing, so no plugin outlives its notification routes.
            let _ = sink.send(plugin_id.clone());
        }
        if self.release_shutdown_started {
            return;
        }
        // Declarative views are no longer valid once their runtime starts deactivating.
        self.ui_state.remove_plugin(&plugin_id);
        self.active_runtime_plugin_ids.remove(&plugin_id);
        self.runtime_generations.remove(&plugin_id);
        let host = self.runtime_hosts.for_plugin(&plugin_id);
        let delivery_tx = self.runtime_delivery_tx.clone();
        self.spawn_owned_task(async move {
            let result = host.lock().await.deactivate_plugin(&plugin_id).await;
            let _ =
                delivery_tx.send(NativePluginRuntimeDelivery::Deactivation { plugin_id, result });
        });
    }

    pub(in crate::workspace) fn take_runtime_intents(&mut self) -> VecDeque<PluginRuntimeIntent> {
        let mut intents = std::mem::take(&mut self.runtime_intents);
        for intent in &mut intents {
            if let PluginRuntimeIntent::ApplyEffects {
                source_action_authority: Some(authority),
                effects,
                ..
            } = intent
                && authority.is_cancelled()
            {
                // An action can become stale after its response was drained but before
                // the workspace opens its tab or applies other requested UI effects.
                effects.clear();
            }
        }
        intents
    }

    pub(in crate::workspace) fn start_oxide_import(
        &mut self,
        store: oxideterm_connections::ConnectionStore,
        plugin_id: String,
        request_id: String,
        bytes: Vec<u8>,
        password: Zeroizing<String>,
        options: oxideterm_plugin_host_api::sync::NativePluginOxideImportOptions,
        progress_registration_id: Option<String>,
        response_tx: std::sync::mpsc::Sender<plugin_runtime::PluginResponse>,
    ) {
        if self.release_shutdown_started {
            // Dropping these owned inputs also erases the zeroizing password.
            let _ = response_tx.send(plugin_workspace_released_response(request_id));
            return;
        }
        let operation_id = self.next_oxide_import_id;
        self.next_oxide_import_id = self.next_oxide_import_id.wrapping_add(1).max(1);
        let oxideterm_plugin_host_api::sync::NativePluginOxideImportOptions {
            oxide_options,
            import_app_settings,
            selected_app_settings_sections,
            import_plugin_settings,
            selected_plugin_ids,
            import_quick_commands,
            quick_command_strategy,
        } = options;
        self.oxide_import_contexts.insert(
            operation_id,
            PluginOxideImportContext {
                plugin_id: Arc::from(plugin_id),
                progress_registration_id: progress_registration_id.map(Arc::from),
                request_id,
                options: NativePluginOxidePostImportOptions {
                    import_app_settings,
                    selected_app_settings_sections,
                    import_plugin_settings,
                    selected_plugin_ids,
                    import_quick_commands,
                    quick_command_strategy,
                },
                response_tx,
            },
        );

        let delivery_tx = self.oxide_import_delivery_tx.clone();
        std::thread::spawn(move || {
            let mut store = store;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                oxideterm_plugin_host_api::sync::native_plugin_apply_oxide_import_core_with_progress(
                    &mut store,
                    &bytes,
                    &password,
                    oxide_options,
                    |stage, current, total| {
                        let _ = delivery_tx.send(
                            NativePluginOxideImportWorkerMessage::Progress {
                                operation_id,
                                stage: stage.to_string(),
                                current,
                                total,
                            },
                        );
                    },
                )
            }))
            .map_err(|_| ())
            .and_then(|result| {
                result
                    .map(|envelope| NativePluginOxideImportCoreResult { store, envelope })
                    .map_err(|error| {
                        // Import errors may include paths or decrypted payload details.
                        let _sensitive_error = Zeroizing::new(error);
                    })
            });
            let _ = delivery_tx.send(NativePluginOxideImportWorkerMessage::Done {
                operation_id,
                result,
            });
        });
    }

    pub(in crate::workspace) fn take_oxide_import_intents(
        &mut self,
    ) -> VecDeque<PluginOxideImportIntent> {
        std::mem::take(&mut self.oxide_import_intents)
    }

    pub(in crate::workspace) fn start_package_install(
        &mut self,
        settings_path: PathBuf,
        expected_id: Option<String>,
        download_url: Zeroizing<String>,
        checksum: Option<String>,
        overwrite: bool,
        retired_desktops: Vec<std::thread::JoinHandle<()>>,
    ) -> bool {
        if self.manager_operation_in_flight() || self.release_shutdown_started {
            return false;
        }
        self.manager_operation_in_flight = true;
        self.mark_package_install(expected_id.as_deref());
        self.remote_desktop_install_pending = self
            .registry
            .remote_desktop_providers()
            .into_iter()
            .filter(|provider| {
                overwrite && expected_id.as_ref().is_none_or(|id| id == &provider.id)
            })
            .map(|provider| provider.id)
            .collect();
        if overwrite
            && expected_id
                .as_deref()
                .is_none_or(|id| id == "com.oxideterm.terminal.mosh")
        {
            self.remote_desktop_install_pending
                .insert("com.oxideterm.terminal.mosh".into());
        }
        if overwrite
            && expected_id
                .as_deref()
                .is_none_or(|id| id == "com.oxideterm.terminal.et")
        {
            self.remote_desktop_install_pending
                .insert("com.oxideterm.terminal.et".into());
        }
        #[cfg(windows)]
        let retired_desktops =
            self.retire_x11_for_install(expected_id.as_deref(), overwrite, retired_desktops);
        let delivery_tx = self.manager_delivery_tx.clone();
        let mut audit = plugin_management_audit(
            expected_id.as_deref(),
            if overwrite {
                "plugin_upgrade"
            } else {
                "plugin_install"
            },
        );
        self.spawn_owned_task(async move {
            if !retired_desktops.is_empty() {
                let _ = tokio::task::spawn_blocking(move || {
                    for worker in retired_desktops {
                        let _ = worker.join();
                    }
                })
                .await;
            }
            let result = match (expected_id.as_deref(), checksum.as_deref()) {
                (Some(expected_id), Some(checksum)) => {
                    plugin_host::NativePluginRegistry::install_managed_plugin_package_from_url(
                        &settings_path,
                        expected_id,
                        download_url.trim(),
                        checksum,
                        overwrite,
                    )
                    .await
                }
                (Some(_), None) => Err("Marketplace plugin package is missing SHA-256".to_string()),
                (None, checksum) => {
                    plugin_host::NativePluginRegistry::install_plugin_package_from_url(
                        &settings_path,
                        download_url.trim(),
                        checksum,
                        overwrite,
                    )
                    .await
                }
            };
            let outcome = match result {
                Ok(result) => {
                    audit.summary(&result.manifest.id);
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Succeeded,
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                    plugin_manager::NativePluginInstallOutcome::Installed(result)
                }
                Err(error) => {
                    let error = Zeroizing::new(error);
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Failed,
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                    match plugin_host::native_plugin_conflict_id(&error) {
                        Some(plugin_id) => {
                            plugin_manager::NativePluginInstallOutcome::Conflict { plugin_id }
                        }
                        None => plugin_manager::NativePluginInstallOutcome::Failed,
                    }
                }
            };
            // Move the original request values into the result; no duplicate
            // URL or checksum is retained while the package worker runs.
            let _ = delivery_tx.send(plugin_manager::NativePluginManagerDelivery::Install {
                expected_id,
                download_url,
                checksum,
                outcome,
            });
        });
        true
    }

    pub(in crate::workspace) fn start_marketplace_load(&mut self) -> bool {
        if self.manager_state.marketplace_load_state
            == plugin_manager::NativePluginMarketplaceLoadState::Loading
            || self.release_shutdown_started
        {
            return false;
        }
        let cached = self.manager_state.marketplace_load_state
            == plugin_manager::NativePluginMarketplaceLoadState::Cached;
        self.manager_state.marketplace_load_state =
            plugin_manager::NativePluginMarketplaceLoadState::Loading;
        let delivery_tx = self.manager_delivery_tx.clone();
        let settings_path = self.registry.config_path().with_file_name("settings.json");
        let installed_ids = self
            .registry
            .plugins()
            .iter()
            .map(|plugin| plugin.manifest.id.clone())
            .collect::<Vec<_>>();
        self.manager_state.pending_histories.clear();
        self.manager_state.failed_histories.clear();
        self.manager_state.history_page_ids.clear();
        if let Some(cancellation) = self.catalog_history_cancellation.take() {
            cancellation.cancel();
        }
        self.spawn_owned_task(async move {
            if cached {
                // Opening the marketplace after startup should not issue a second
                // network request or rewrite the same catalog.
                match plugin_host::NativePluginRegistry::cached_official_catalog(
                    &settings_path,
                    &installed_ids,
                ) {
                    Ok(Some(registry)) => {
                        let _ = delivery_tx.send(
                            plugin_manager::NativePluginManagerDelivery::LoadMarketplace(Some(
                                registry,
                            )),
                        );
                        return;
                    }
                    Ok(None) => {}
                    Err(error) => drop(Zeroizing::new(error)),
                }
            }
            let registry = match tokio::time::timeout(NATIVE_PLUGIN_LIFECYCLE_TIMEOUT, async {
                let mut registry =
                    plugin_host::NativePluginRegistry::fetch_official_plugin_registry().await?;
                plugin_host::NativePluginRegistry::hydrate_registry_histories(
                    &settings_path,
                    &mut registry,
                    &installed_ids,
                )
                .await?;
                Ok::<_, String>(registry)
            })
            .await
            {
                Ok(Ok(registry)) => {
                    match plugin_host::NativePluginRegistry::cache_official_catalog(
                        &settings_path,
                        &registry,
                    ) {
                        Ok(()) => Some(registry),
                        Err(error) => {
                            drop(Zeroizing::new(error));
                            None
                        }
                    }
                }
                Ok(Err(error)) => {
                    drop(Zeroizing::new(error));
                    None
                }
                Err(_) => None,
            };
            let _ = delivery_tx
                .send(plugin_manager::NativePluginManagerDelivery::LoadMarketplace(registry));
        });
        true
    }

    pub(in crate::workspace) fn start_catalog_history_load(&mut self, ids: Vec<String>) {
        if self.release_shutdown_started {
            return;
        }
        if ids != self.manager_state.history_page_ids {
            if let Some(cancellation) = self.catalog_history_cancellation.take() {
                cancellation.cancel();
            }
            self.manager_state.pending_histories.clear();
            self.manager_state.history_page_ids = ids.clone();
        }
        let installed = self
            .registry
            .plugins()
            .iter()
            .map(|plugin| plugin.manifest.id.as_str())
            .collect::<Vec<_>>();
        for entry in &mut self.manager_state.marketplace_entries {
            if entry.history.is_some()
                && !ids.contains(&entry.id)
                && !installed.contains(&entry.id.as_str())
            {
                *entry = plugin_host::NativePluginRegistry::registry_summary(entry);
            }
        }
        let expected = self
            .manager_state
            .marketplace_entries
            .iter()
            .filter(|entry| {
                ids.contains(&entry.id)
                    && entry.history_pending()
                    && !self.manager_state.pending_histories.contains(&entry.id)
                    && !self.manager_state.failed_histories.contains(&entry.id)
            })
            .cloned()
            .collect::<Vec<_>>();
        if expected.is_empty() {
            return;
        }
        self.manager_state
            .pending_histories
            .extend(expected.iter().map(|entry| entry.id.clone()));
        let settings = self.registry.config_path().with_file_name("settings.json");
        let tx = self.manager_delivery_tx.clone();
        let cancellation = tokio_util::sync::CancellationToken::new();
        self.catalog_history_cancellation = Some(cancellation.clone());
        self.spawn_owned_task(async move {
            let results = tokio::select! {
                _ = cancellation.cancelled() => return,
                results = plugin_host::NativePluginRegistry::fetch_registry_histories(&settings,&expected) => results,
            };
            let _ = tx.send(plugin_manager::NativePluginManagerDelivery::CatalogHistories {expected,results});
        });
    }

    pub(in crate::workspace) fn start_compatibility_refresh(&mut self) {
        // The owned fetch is cancelled with this entity; offline startup uses the last cache.
        if !self.registry.plugins().is_empty() && self.start_marketplace_load() {
            self.compatibility_refresh_pending = true;
        }
    }

    #[cfg(windows)]
    fn retire_x11_for_install(
        &mut self,
        id: Option<&str>,
        overwrite: bool,
        workers: Vec<std::thread::JoinHandle<()>>,
    ) -> Vec<std::thread::JoinHandle<()>> {
        let provider = plugin_host::NativePluginRegistry::VCXSRV_ID;
        if overwrite && id.is_none_or(|id| id == provider) {
            self.remote_desktop_install_pending.insert(provider.into());
            return self.retire_x11_for_change(id, workers);
        }
        workers
    }

    pub(in crate::workspace) fn start_managed_package_install(
        &mut self,
        settings_path: PathBuf,
        expected_id: String,
        checksum: String,
        package_bytes: Zeroizing<Vec<u8>>,
        overwrite: bool,
        cancellation: tokio_util::sync::CancellationToken,
        retired_desktops: Vec<std::thread::JoinHandle<()>>,
    ) -> Option<
        tokio::sync::oneshot::Receiver<Result<plugin_host::NativePluginUrlInstallResult, String>>,
    > {
        if self.manager_operation_in_flight() || self.release_shutdown_started {
            return None;
        }
        self.manager_operation_in_flight = true;
        self.remote_desktop_install_pending = self
            .registry
            .remote_desktop_providers()
            .into_iter()
            .filter(|provider| overwrite && expected_id == provider.id)
            .map(|provider| provider.id)
            .collect();
        if overwrite
            && matches!(
                expected_id.as_str(),
                "com.oxideterm.terminal.mosh" | "com.oxideterm.terminal.et"
            )
        {
            self.remote_desktop_install_pending
                .insert(expected_id.clone());
        }
        self.mark_package_install(Some(&expected_id));
        #[cfg(windows)]
        let retired_desktops =
            self.retire_x11_for_install(Some(&expected_id), overwrite, retired_desktops);
        let (result_tx, result_rx) = tokio::sync::oneshot::channel();
        let audit = plugin_management_audit(
            Some(&expected_id),
            if overwrite {
                "plugin_upgrade"
            } else {
                "plugin_install"
            },
        );
        self.spawn_owned_task(async move {
            if !retired_desktops.is_empty() {
                let _ = tokio::task::spawn_blocking(move || {
                    for worker in retired_desktops {
                        let _ = worker.join();
                    }
                })
                .await;
            }
            if cancellation.is_cancelled() {
                audit.finish(
                    oxideterm_audit::AuditOutcome::Cancelled,
                    oxideterm_audit::AuditEvidence::Lifecycle,
                    None,
                    None,
                );
                let _ =
                    result_tx.send(Err(NATIVE_PLUGIN_MANAGED_INSTALL_CANCELLED_CODE.to_owned()));
                return;
            }
            // The package bytes stay zeroizing while the registry validates and extracts them.
            let result = plugin_host::NativePluginRegistry::install_managed_plugin_package(
                &settings_path,
                &expected_id,
                Some(&checksum),
                &package_bytes,
                overwrite,
            );
            audit.finish(
                if result.is_ok() {
                    oxideterm_audit::AuditOutcome::Succeeded
                } else {
                    oxideterm_audit::AuditOutcome::Failed
                },
                oxideterm_audit::AuditEvidence::Protocol,
                None,
                None,
            );
            let _ = result_tx.send(result);
        });
        Some(result_rx)
    }

    pub(in crate::workspace) fn finish_managed_package_install(
        &mut self,
        settings_path: &Path,
        installed: bool,
        cx: &mut gpui::App,
    ) {
        self.manager_operation_in_flight = false;
        self.manager_state.active_install = None;
        self.remote_desktop_install_pending.clear();
        if installed {
            self.replace_registry(
                plugin_host::NativePluginRegistry::discover(settings_path),
                cx,
            );
            return;
        }
        #[cfg(windows)]
        self.sync_x11_runtime();
    }

    pub(in crate::workspace) fn start_local_package_inspect(&mut self, path: PathBuf) -> bool {
        if self.manager_operation_in_flight() || self.release_shutdown_started {
            return false;
        }
        self.manager_operation_in_flight = true;
        let source_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| path.display().to_string());
        let delivery_tx = self.manager_delivery_tx.clone();
        self.spawn_owned_task(async move {
            let result = tokio::task::spawn_blocking(move || {
                plugin_host::NativePluginRegistry::read_and_inspect_plugin_package_file(&path)
                    .map(|(bytes, preview)| (Zeroizing::new(bytes), preview))
            })
            .await
            .map_err(|error| error.to_string())
            .and_then(|result| result);
            let _ = delivery_tx.send(
                plugin_manager::NativePluginManagerDelivery::LocalPackageInspected {
                    source_name,
                    result,
                },
            );
        });
        true
    }

    pub(in crate::workspace) fn start_local_package_install(
        &mut self,
        settings_path: PathBuf,
        expected_id: String,
        sha256: String,
        package_bytes: Zeroizing<Vec<u8>>,
        overwrite: bool,
        retired_desktops: Vec<std::thread::JoinHandle<()>>,
    ) -> bool {
        if self.manager_operation_in_flight() || self.release_shutdown_started {
            return false;
        }
        self.manager_operation_in_flight = true;
        self.remote_desktop_install_pending = self
            .registry
            .plugins()
            .iter()
            .filter(|plugin| plugin.manifest.id == expected_id)
            .filter(|plugin| {
                plugin.manifest.runtime.as_ref().is_some_and(|runtime| {
                    runtime.kind == plugin_host::NativePluginRuntimeKind::RemoteDesktop
                })
            })
            .map(|plugin| plugin.manifest.id.clone())
            .collect();
        if matches!(
            expected_id.as_str(),
            "com.oxideterm.terminal.mosh" | "com.oxideterm.terminal.et"
        ) {
            self.remote_desktop_install_pending
                .insert(expected_id.clone());
        }
        #[cfg(windows)]
        let retired_desktops =
            self.retire_x11_for_install(Some(&expected_id), overwrite, retired_desktops);
        let delivery_tx = self.manager_delivery_tx.clone();
        let mut audit = plugin_management_audit(
            Some(expected_id.as_str()),
            if overwrite {
                "plugin_local_upgrade"
            } else {
                "plugin_local_install"
            },
        );
        self.spawn_owned_task(async move {
            if !retired_desktops.is_empty() {
                let _ = tokio::task::spawn_blocking(move || {
                    for worker in retired_desktops {
                        let _ = worker.join();
                    }
                })
                .await;
            }
            let result = tokio::task::spawn_blocking(move || {
                plugin_host::NativePluginRegistry::install_plugin_package_from_bytes(
                    &settings_path,
                    &package_bytes,
                    Some(&sha256),
                    overwrite,
                )
            })
            .await
            .map_err(|error| error.to_string())
            .and_then(|result| result);
            match &result {
                Ok(installed) => {
                    audit.summary(&installed.manifest.id);
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Succeeded,
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                }
                Err(_) => {
                    audit.finish(
                        oxideterm_audit::AuditOutcome::Failed,
                        oxideterm_audit::AuditEvidence::Protocol,
                        None,
                        None,
                    );
                }
            }
            let _ = delivery_tx.send(
                plugin_manager::NativePluginManagerDelivery::LocalPackageInstalled {
                    plugin_id: expected_id,
                    result,
                },
            );
        });
        true
    }

    pub(in crate::workspace) fn start_update_check(
        &mut self,
        registry_url: Zeroizing<String>,
        installed: Vec<plugin_host::NativePluginInstalledInfo>,
    ) -> bool {
        if self.manager_operation_in_flight() || self.release_shutdown_started {
            return false;
        }
        self.manager_operation_in_flight = true;
        let delivery_tx = self.manager_delivery_tx.clone();
        let settings_path = self.registry.config_path().with_file_name("settings.json");
        self.spawn_owned_task(async move {
            let result =
                match plugin_host::NativePluginRegistry::fetch_plugin_registry(registry_url.trim())
                    .await
                {
                    Ok(mut index) => {
                        let ids = installed
                            .iter()
                            .map(|plugin| plugin.id.clone())
                            .collect::<Vec<_>>();
                        match plugin_host::NativePluginRegistry::hydrate_registry_histories(
                            &settings_path,
                            &mut index,
                            &ids,
                        )
                        .await
                        {
                            Ok(()) => {
                                Some(plugin_host::NativePluginRegistry::check_plugin_updates(
                                    index, &installed,
                                ))
                            }
                            Err(error) => {
                                drop(Zeroizing::new(error));
                                None
                            }
                        }
                    }
                    Err(error) => {
                        // Registry errors may echo credential-bearing URLs.
                        drop(Zeroizing::new(error));
                        None
                    }
                };
            let _ = delivery_tx.send(plugin_manager::NativePluginManagerDelivery::CheckUpdates(
                result,
            ));
        });
        true
    }

    pub(in crate::workspace) fn apply_manager_deliveries(
        &mut self,
        settings_path: &std::path::Path,
        i18n: &I18n,
        cx: &mut App,
    ) -> (bool, Vec<PathBuf>) {
        let mut bootstrap_runtime = false;
        let mut imported_backgrounds = Vec::new();
        while let Some(delivery) = self.manager_deliveries.pop_front() {
            #[cfg(windows)]
            let install_finished = matches!(
                &delivery,
                plugin_manager::NativePluginManagerDelivery::Install { .. }
                    | plugin_manager::NativePluginManagerDelivery::LocalPackageInstalled { .. }
            );
            if let plugin_manager::NativePluginManagerDelivery::Install {
                outcome: plugin_manager::NativePluginInstallOutcome::Installed(result),
                ..
            }
            | plugin_manager::NativePluginManagerDelivery::LocalPackageInstalled {
                result: Ok(result),
                ..
            } = &delivery
            {
                imported_backgrounds.extend_from_slice(&result.imported_backgrounds);
            }
            bootstrap_runtime |= self.apply_manager_delivery(delivery, settings_path, i18n, cx);
            #[cfg(windows)]
            if install_finished {
                self.sync_x11_runtime();
            }
        }
        (bootstrap_runtime, imported_backgrounds)
    }

    fn apply_manager_delivery(
        &mut self,
        delivery: plugin_manager::NativePluginManagerDelivery,
        settings_path: &std::path::Path,
        i18n: &I18n,
        cx: &mut App,
    ) -> bool {
        match delivery {
            plugin_manager::NativePluginManagerDelivery::CatalogHistories { expected, results } => {
                let mut changed = false;
                for (id, result) in results {
                    if !self.manager_state.history_page_ids.contains(&id) {
                        continue;
                    }
                    let Some(original) = expected.iter().find(|entry| entry.id == id) else {
                        continue;
                    };
                    let Some(entry) = self
                        .manager_state
                        .marketplace_entries
                        .iter_mut()
                        .find(|entry| entry.id == id && entry.history == original.history)
                    else {
                        continue;
                    };
                    self.manager_state.pending_histories.remove(&id);
                    match result {
                        Ok(history) => {
                            *entry = history;
                            changed = true;
                        }
                        Err(error) => {
                            drop(Zeroizing::new(error));
                            self.manager_state.failed_histories.insert(id);
                        }
                    }
                }
                if changed {
                    let _ = plugin_host::NativePluginRegistry::cache_official_catalog(
                        settings_path,
                        &plugin_host::NativePluginRegistryIndex {
                            version: self.manager_state.catalog_version,
                            plugins: self.manager_state.marketplace_entries.clone(),
                        },
                    );
                }
                self.manager_state.section_list_state.splice(
                    plugin_manager::PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX
                        ..plugin_manager::PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX + 1,
                    1,
                );
                false
            }
            plugin_manager::NativePluginManagerDelivery::Install {
                expected_id,
                download_url,
                checksum,
                outcome,
            } => {
                self.manager_state.active_install = None;
                if let Some(id) = &expected_id {
                    if matches!(&outcome, plugin_manager::NativePluginInstallOutcome::Failed) {
                        self.manager_state.failed_install_ids.insert(id.clone());
                    } else {
                        self.manager_state.failed_install_ids.remove(id);
                    }
                }
                match outcome {
                    plugin_manager::NativePluginInstallOutcome::Installed(result) => {
                        let installed_id = result.manifest.id.clone();
                        self.manager_state.failed_install_ids.remove(&installed_id);
                        let message = i18n
                            .t("plugin.url_install_success")
                            .replace("{{name}}", &result.manifest.name);
                        self.replace_registry(
                            plugin_host::NativePluginRegistry::discover(settings_path),
                            cx,
                        );
                        self.manager_state
                            .available_updates
                            .retain(|entry| entry.id != installed_id);
                        self.manager_state.pending_overwrite = None;
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Success(message);
                        true
                    }
                    plugin_manager::NativePluginInstallOutcome::Conflict { plugin_id } => {
                        // The retry keeps the only secret-bearing URL owner.
                        self.manager_state.pending_overwrite =
                            Some(plugin_manager::NativePluginPendingOverwrite {
                                plugin_id,
                                expected_id,
                                download_url,
                                checksum,
                            });
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Error(
                                i18n.t("plugin.url_conflict_title"),
                            );
                        false
                    }
                    plugin_manager::NativePluginInstallOutcome::Failed => {
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Error(
                                i18n.t("plugin.install_error"),
                            );
                        false
                    }
                }
            }
            plugin_manager::NativePluginManagerDelivery::LocalPackageInspected {
                source_name,
                result,
            } => {
                match result {
                    Ok((package_bytes, preview)) => {
                        let installed_version = self
                            .registry
                            .plugins()
                            .iter()
                            .find(|plugin| plugin.manifest.id == preview.manifest.id)
                            .map(|plugin| plugin.manifest.version.clone());
                        self.manager_state.pending_local_install =
                            Some(plugin_manager::NativePluginPendingLocalInstall {
                                source_name,
                                package_bytes,
                                preview,
                                installed_version,
                            });
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Idle;
                    }
                    Err(error) => {
                        self.manager_state.pending_local_install = None;
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Error(
                                i18n.t("plugin.local_import_error")
                                    .replace("{{error}}", &error),
                            );
                    }
                }
                self.manager_state.section_list_state.splice(0..1, 1);
                false
            }
            plugin_manager::NativePluginManagerDelivery::LocalPackageInstalled {
                plugin_id,
                result,
            } => {
                self.manager_state.active_install = None;
                match result {
                    Ok(installed) => {
                        let installed_id = installed.manifest.id.clone();
                        self.manager_state.failed_install_ids.remove(&installed_id);
                        let message = i18n
                            .t("plugin.url_install_success")
                            .replace("{{name}}", &installed.manifest.name);
                        self.replace_registry(
                            plugin_host::NativePluginRegistry::discover(settings_path),
                            cx,
                        );
                        self.manager_state
                            .available_updates
                            .retain(|entry| entry.id != installed_id);
                        self.manager_state.pending_local_install = None;
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Success(message);
                        self.manager_state.section_list_state.splice(0..1, 1);
                        true
                    }
                    Err(error) => {
                        self.manager_state.failed_install_ids.insert(plugin_id);
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Error(
                                i18n.t("plugin.local_import_error")
                                    .replace("{{error}}", &error),
                            );
                        self.manager_state.section_list_state.splice(0..1, 1);
                        false
                    }
                }
            }
            plugin_manager::NativePluginManagerDelivery::LoadMarketplace(result) => {
                let initial_refresh = std::mem::take(&mut self.compatibility_refresh_pending);
                if initial_refresh && result.is_some() {
                    self.replace_registry(
                        plugin_host::NativePluginRegistry::discover(settings_path),
                        cx,
                    );
                }
                match result {
                    Some(registry) => {
                        let installed = self
                            .registry
                            .plugins()
                            .iter()
                            .map(|plugin| plugin_host::NativePluginInstalledInfo {
                                id: plugin.manifest.id.clone(),
                                version: plugin.manifest.version.clone(),
                            })
                            .collect::<Vec<_>>();
                        self.manager_state.available_updates =
                            plugin_host::NativePluginRegistry::check_plugin_updates(
                                &registry, &installed,
                            );
                        self.manager_state.catalog_version = registry.version;
                        // Discovery already retained language hints, tags, and compatibility
                        // corrections. A tab opened mid-refresh needs the full result now.
                        if initial_refresh
                            && self.manager_state.active_tab
                                != plugin_manager::NativePluginManagerTab::Marketplace
                        {
                            self.manager_state.marketplace_load_state =
                                plugin_manager::NativePluginMarketplaceLoadState::Cached;
                        } else {
                            self.manager_state.marketplace_entries = registry.plugins;
                            self.manager_state.marketplace_load_state =
                                plugin_manager::NativePluginMarketplaceLoadState::Loaded;
                        }
                        self.sync_language_plugins(cx);
                        self.sync_remote_agent_plugins();
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Idle;
                    }
                    None => {
                        self.manager_state.marketplace_load_state =
                            plugin_manager::NativePluginMarketplaceLoadState::Failed;
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Error(
                                i18n.t("plugin.marketplace_load_error"),
                            );
                    }
                }
                self.manager_state.section_list_state.splice(
                    plugin_manager::PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX
                        ..plugin_manager::PLUGIN_MANAGER_TABBED_CONTENT_SECTION_INDEX + 1,
                    1,
                );
                initial_refresh
            }
            plugin_manager::NativePluginManagerDelivery::CheckUpdates(result) => {
                match result {
                    Some(updates) => {
                        let update_count = updates.len();
                        self.manager_state.available_updates = updates;
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Success(format!(
                                "{update_count} {}",
                                i18n.t("plugin.updates")
                            ));
                    }
                    None => {
                        self.manager_state.operation_status =
                            plugin_manager::NativePluginManagerOperationStatus::Error(
                                i18n.t("plugin.registry_error"),
                            );
                    }
                }
                false
            }
        }
    }

    pub(in crate::workspace) fn runtime_request_senders(&self) -> PluginRuntimeRequestSenders {
        // These are lightweight channel endpoints; request payloads stay unique
        // and are moved through the channels without being cloned.
        PluginRuntimeRequestSenders {
            confirm: self.confirm_tx.clone(),
            terminal: self.terminal_tx.clone(),
            sync: self.sync_tx.clone(),
        }
    }

    pub(in crate::workspace) fn promote_confirm_request(&mut self) -> bool {
        if self.confirm.is_some() {
            return false;
        }
        let Ok(request) = self.confirm_rx.try_recv() else {
            return false;
        };
        self.confirm = Some(request.into());
        self.confirm_presence.reopen();
        true
    }

    pub(in crate::workspace) fn confirm_dialog(&self) -> Option<&NativePluginConfirmDialog> {
        self.confirm.as_ref()
    }

    pub(in crate::workspace) fn confirm_phase(&self) -> oxideterm_gpui_ui::motion::ExitPhase {
        self.confirm_presence.phase()
    }

    pub(in crate::workspace) fn begin_confirm_exit(&mut self, confirmed: bool) -> Option<u64> {
        let dialog = self.confirm.as_mut()?;
        let generation = self.confirm_presence.begin_exit()?;
        // Resolve exactly once while retaining the dialog for its exit frame.
        dialog.respond(confirmed);
        Some(generation)
    }

    pub(in crate::workspace) fn finish_confirm_exit(&mut self, generation: u64) -> bool {
        if !self.confirm_presence.finish_exit(generation) {
            return false;
        }
        self.confirm = None;
        self.promote_confirm_request()
    }

    pub(in crate::workspace) fn take_terminal_requests(
        &mut self,
    ) -> delivery::ChannelDrain<NativePluginTerminalRequest> {
        delivery::drain_channel(&self.terminal_rx, delivery::USER_ACTION_DELIVERY_BUDGET)
    }

    pub(in crate::workspace) fn take_sync_requests(
        &mut self,
    ) -> delivery::ChannelDrain<NativePluginSyncRequest> {
        delivery::drain_channel(&self.sync_rx, delivery::USER_ACTION_DELIVERY_BUDGET)
    }

    pub(in crate::workspace) fn enqueue_product_ui_effect(
        &mut self,
        effect: NativePluginProductUiEffect,
    ) {
        self.product_ui_effects.push_back(effect);
        self.runtime_request_wake.mark();
    }

    pub(in crate::workspace) fn take_product_ui_effects(
        &mut self,
    ) -> (VecDeque<NativePluginProductUiEffect>, bool) {
        let started_at = Instant::now();
        let mut effects = VecDeque::new();
        while delivery::USER_ACTION_DELIVERY_BUDGET.allows_next(effects.len(), started_at.elapsed())
        {
            let Some(effect) = self.product_ui_effects.pop_front() else {
                break;
            };
            effects.push_back(effect);
        }
        (effects, !self.product_ui_effects.is_empty())
    }

    pub(in crate::workspace) fn mark_runtime_requests_ready(&self) {
        self.runtime_request_wake.mark();
    }

    pub(in crate::workspace) fn start_runtime_services(&mut self) -> bool {
        if self.runtime_services_started || self.release_shutdown_started {
            return false;
        }
        self.runtime_services_started = true;
        true
    }

    fn schedule_release_shutdown(&self, cx: &mut Context<Self>) {
        cx.on_release(|entity, _| {
            entity.begin_release_shutdown();
        })
        .detach();
    }

    fn begin_release_shutdown(&mut self) -> bool {
        if self.release_shutdown_started {
            return false;
        }
        self.release_shutdown_started = true;
        for (_, live) in self.discovery_lifetimes.drain() {
            live.cancel();
        }
        self.retire_security_key(None);
        #[cfg(windows)]
        self.x11_reapers.extend(self.x11_runtime.configure(None));
        self.uninstall_task.take();
        self.runtime_services_started = false;
        self.manager_operation_in_flight = false;
        // Dropping queued requests erases their URL buffers with the runtime owner.
        self.manager_state.install_queue.clear();
        self.manager_state.active_install = None;
        self.manager_state.pending_overwrite = None;
        self.manager_state.pending_local_install = None;
        self.subscription_sampler_running = false;
        self.subscription_sampler_generation = self.subscription_sampler_generation.wrapping_add(1);
        self.subscription_sampler_task.take();
        self.subscription_samples.clear();
        self.subscription_snapshots.clear();

        // Stopping every wake rejects new foreground delivery before receivers drop.
        self.manager_delivery_tx.wake().stop();
        self.runtime_delivery_tx.wake().stop();
        self.runtime_request_wake.stop();
        self.oxide_import_delivery_tx.wake().stop();
        self.subscription_wake.stop();
        self.reject_pending_runtime_requests();

        let abort_handles = self
            .owned_tasks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .drain()
            .filter_map(|(_, handle)| handle)
            .collect::<Vec<_>>();
        for abort_handle in abort_handles {
            abort_handle.abort();
        }
        // Dropping queued producer results releases owned URLs and import data promptly.
        while let Ok(delivery) = self.runtime_delivery_rx.try_recv() {
            drop(delivery);
        }
        while let Ok(delivery) = self.manager_delivery_rx.try_recv() {
            drop(delivery);
        }
        while let Ok(delivery) = self.oxide_import_delivery_rx.try_recv() {
            drop(delivery);
        }

        let mut plugin_ids = std::mem::take(&mut self.active_runtime_plugin_ids);
        plugin_ids.extend(
            self.registry
                .plugins()
                .iter()
                .filter(|plugin| {
                    matches!(
                        plugin.state,
                        plugin_host::NativePluginState::ReadyProcess
                            | plugin_host::NativePluginState::ReadyWasm
                            | plugin_host::NativePluginState::Loading
                            | plugin_host::NativePluginState::Active
                    )
                })
                .map(|plugin| plugin.manifest.id.clone()),
        );
        let mut plugin_ids = plugin_ids.into_iter().collect::<Vec<_>>();
        plugin_ids.sort_unstable();

        #[cfg(test)]
        {
            if let Some(invocations) = &self.release_shutdown_invocations {
                invocations.fetch_add(1, Ordering::SeqCst);
            }
            if let Some(targets) = &self.release_shutdown_targets {
                targets.store(plugin_ids.len(), Ordering::SeqCst);
            }
        }

        let hosts = self.runtime_hosts.clone();
        self.task_runtime.spawn(async move {
            // One total deadline bounds lock acquisition and every process/WASM teardown.
            let _ = tokio::time::timeout(NATIVE_PLUGIN_RELEASE_SHUTDOWN_TIMEOUT, async move {
                for plugin_id in plugin_ids {
                    let host = hosts.for_plugin(&plugin_id);
                    let _ = host.lock().await.deactivate_plugin(&plugin_id).await;
                }
            })
            .await;
        });
        true
    }

    fn reject_pending_runtime_requests(&mut self) {
        if let Some(mut dialog) = self.confirm.take() {
            dialog.respond(false);
        }
        while let Ok(request) = self.confirm_rx.try_recv() {
            let _ = request.response_tx.send(false);
        }
        while let Ok(request) = self.terminal_rx.try_recv() {
            let response = plugin_workspace_released_response(request.request_id);
            let _ = request.response_tx.send(response);
            // The action is dropped in place; terminal text is never cloned for shutdown.
            drop(request.action);
        }
        while let Ok(request) = self.sync_rx.try_recv() {
            let response = plugin_workspace_released_response(request.request_id);
            let _ = request.response_tx.send(response);
            // ImportOxide owns a Zeroizing password that is erased when this action drops.
            drop(request.action);
        }
        for (_, context) in self.oxide_import_contexts.drain() {
            let response = plugin_workspace_released_response(context.request_id);
            let _ = context.response_tx.send(response);
        }
        while let Some(intent) = self.oxide_import_intents.pop_front() {
            if let PluginOxideImportIntent::Complete {
                request_id,
                response_tx,
                ..
            } = intent
            {
                let _ = response_tx.send(plugin_workspace_released_response(request_id));
            }
        }
        self.product_ui_effects.clear();
        self.runtime_intents.clear();
        self.manager_deliveries.clear();
    }

    pub(in crate::workspace) fn configure_subscription_samples(
        &mut self,
        samples: Vec<(PluginSubscriptionSample, serde_json::Value)>,
        event_log_last_id: Option<u64>,
        cx: &mut Context<Self>,
    ) {
        if self.release_shutdown_started {
            return;
        }
        // These samples serve registered runtime event subscriptions. They are
        // intentionally independent from Plugin Manager page visibility.
        let sample_kinds = samples.iter().map(|(kind, _)| *kind).collect::<Vec<_>>();
        self.subscription_samples = sample_kinds;
        self.subscription_snapshots = samples.into_iter().collect();
        if let Some(last_id) = event_log_last_id {
            self.event_log_last_id = last_id;
        }

        if self.subscription_samples.is_empty() {
            self.subscription_sampler_running = false;
            self.subscription_sampler_generation =
                self.subscription_sampler_generation.wrapping_add(1);
            self.subscription_wake.stop();
            self.subscription_sampler_task.take();
            return;
        }
        if self.subscription_sampler_running {
            self.subscription_wake.mark();
            return;
        }

        self.subscription_sampler_running = true;
        self.subscription_sampler_generation = self.subscription_sampler_generation.wrapping_add(1);
        self.subscription_wake = delivery::ActiveDeliveryWake::default();
        let generation = self.subscription_sampler_generation;
        let wake = self.subscription_wake.clone();
        self.subscription_sampler_task = Some(cx.spawn(async move |entity, cx| {
            // Event-driven delivery: sleep indefinitely on `Notify` while idle
            // and coalesce bursts within one 80ms window.
            let mut last_sampled_at: Option<Instant> = None;
            loop {
                if !wake.take() {
                    if wake.is_stopped() {
                        break;
                    }
                    wake.wait().await;
                    if wake.is_stopped() && !wake.take() {
                        break;
                    }
                }
                if let Some(last) = last_sampled_at {
                    let remaining =
                        NATIVE_PLUGIN_DELIVERY_COALESCE_INTERVAL.saturating_sub(last.elapsed());
                    if !remaining.is_zero() {
                        Timer::after(remaining).await;
                        if wake.is_stopped() {
                            break;
                        }
                        // Absorb any edges marked while coalescing.
                        let _ = wake.take();
                    }
                }
                let keep_running = entity
                    .update(cx, |entity, cx| {
                        if !entity.subscription_sampler_running
                            || entity.subscription_sampler_generation != generation
                        {
                            return false;
                        }
                        cx.emit(PluginWorkspaceEvent::RuntimeSubscriptionSampleDue);
                        true
                    })
                    .unwrap_or(false);
                if !keep_running {
                    break;
                }
                last_sampled_at = Some(Instant::now());
            }
        }));
    }

    pub(in crate::workspace) fn request_subscription_sample(&self) {
        if self.subscription_sampler_running {
            self.subscription_wake.mark();
        }
    }

    pub(in crate::workspace) fn subscription_samples(&self) -> Vec<PluginSubscriptionSample> {
        self.subscription_samples.clone()
    }

    pub(in crate::workspace) fn update_subscription_snapshot(
        &mut self,
        kind: PluginSubscriptionSample,
        next: serde_json::Value,
    ) -> (Option<serde_json::Value>, serde_json::Value) {
        let Some(previous) = self.subscription_snapshots.get_mut(&kind) else {
            return (None, next);
        };
        if *previous == next {
            return (None, next);
        }
        let retained = next.clone();
        let previous = std::mem::replace(previous, retained);
        (Some(previous), next)
    }

    pub(in crate::workspace) fn transfer_progress_due(&mut self, interval: Duration) -> bool {
        let due = self
            .transfer_progress_last_emitted
            .map(|last_emitted| last_emitted.elapsed() >= interval)
            .unwrap_or(true);
        if due {
            self.transfer_progress_last_emitted = Some(Instant::now());
        }
        due
    }

    pub(in crate::workspace) fn runtime_profiler_metrics_due(
        &mut self,
        interval: Duration,
    ) -> bool {
        let due = self
            .runtime_profiler_last_emitted
            .map(|last_emitted| last_emitted.elapsed() >= interval)
            .unwrap_or(true);
        if due {
            self.runtime_profiler_last_emitted = Some(Instant::now());
        }
        due
    }

    pub(in crate::workspace) fn advance_event_log_last_id(&mut self, next_last_id: u64) -> u64 {
        std::mem::replace(&mut self.event_log_last_id, next_last_id)
    }

    fn schedule_runtime_delivery(&self, cx: &mut Context<Self>) {
        let delivery_wake = self.runtime_delivery_tx.wake();
        let release_wake = delivery_wake.clone();
        cx.on_release(move |_, _| {
            // Runtime workers may finish independently, but this UI waiter is workspace-scoped.
            release_wake.stop();
        })
        .detach();
        cx.spawn(async move |entity, cx| {
            loop {
                delivery_wake.wait().await;
                let should_drain = delivery_wake.take();
                let stopped = delivery_wake.is_stopped();
                if should_drain {
                    let backlog_remaining = entity
                        .update(cx, |entity, cx| entity.drain_runtime_deliveries(cx))
                        .unwrap_or(false);
                    if backlog_remaining {
                        delivery_wake.mark();
                    }
                }
                if stopped {
                    break;
                }
            }
        })
        .detach();
    }

    fn schedule_runtime_pushes(
        &self,
        host: plugin_runtime::SharedRuntimeHost,
        lifetime: tokio_util::sync::CancellationToken,
    ) {
        let delivery = self.runtime_delivery_tx.clone();
        // The entity cancels this owner on release. Acknowledgement bounds UI
        // backlog even when the plugin produces faster than GPUI can render.
        self.spawn_owned_task(async move {
            let wake = host.lock().await.output_wake();
            loop {
                tokio::select! {
                    _ = lifetime.cancelled() => return,
                    _ = wake.notified() => {}
                }
                let (resolver, ready) = tokio::sync::oneshot::channel();
                if delivery
                    .send(NativePluginRuntimeDelivery::PreparePush { resolver })
                    .is_err()
                {
                    return;
                }
                let Ok(resolver) = ready.await else {
                    return;
                };
                let pushes = {
                    let mut host = host.lock().await;
                    host.set_host_api_resolver(resolver);
                    host.receive_pending_output().await
                };
                for (plugin_id, generation, result) in pushes {
                    let (consumed, receipt) = tokio::sync::oneshot::channel();
                    if delivery
                        .send(NativePluginRuntimeDelivery::Push {
                            plugin_id,
                            generation,
                            source_action_authority: None,
                            result,
                            consumed,
                        })
                        .is_err()
                    {
                        return;
                    }
                    if receipt.await.is_err() {
                        return;
                    }
                }
            }
        });
    }

    fn drain_runtime_deliveries(&mut self, cx: &mut Context<Self>) -> bool {
        let drain = delivery::drain_channel(
            &self.runtime_delivery_rx,
            delivery::LIFECYCLE_DELIVERY_BUDGET,
        );
        if !drain.items.is_empty() {
            for delivery in drain.items {
                let intent = self.apply_runtime_delivery(delivery);
                self.runtime_intents.push_back(intent);
            }
            cx.emit(PluginWorkspaceEvent::RuntimeIntentsReady);
            cx.notify();
        }
        drain.outcome.backlog_remaining
    }

    fn apply_runtime_delivery(
        &mut self,
        delivery: NativePluginRuntimeDelivery,
    ) -> PluginRuntimeIntent {
        match delivery {
            NativePluginRuntimeDelivery::ConnectionClose {
                plugin_id,
                generation,
                result,
            } => {
                if self.runtime_generations.get(&plugin_id) != Some(&generation) {
                    return PluginRuntimeIntent::StateChanged;
                }
                if !matches!(result, Ok(ref dispatch) if matches!(dispatch.response.result, plugin_runtime::PluginResponseResult::Ok { .. }))
                {
                    self.start_runtime_deactivation(plugin_id.clone(), RuntimeStop::Failure);
                    let _ = self.registry_mut().mark_runtime_error(
                        &plugin_id,
                        NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC.into(),
                    );
                    return PluginRuntimeIntent::StateChanged;
                }
                self.apply_command_dispatch_result(plugin_id, None, result)
            }
            NativePluginRuntimeDelivery::ConnectionOpen {
                plugin_id,
                instance_id,
                generation,
                result,
            } => {
                if self.runtime_generations.get(&plugin_id) != Some(&generation) {
                    return PluginRuntimeIntent::StateChanged;
                }
                if result.is_err() {
                    self.start_runtime_deactivation(plugin_id.clone(), RuntimeStop::Failure);
                    let _ = self.registry_mut().mark_runtime_error(
                        &plugin_id,
                        NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC.into(),
                    );
                    return PluginRuntimeIntent::StateChanged;
                }
                let value = result
                    .as_ref()
                    .ok()
                    .and_then(|dispatch| match &dispatch.response.result {
                        plugin_runtime::PluginResponseResult::Ok { value } => Some(value.clone()),
                        _ => None,
                    })
                    .unwrap_or(serde_json::Value::Null);
                self.enqueue_product_ui_effect(NativePluginProductUiEffect {
                    plugin_id: plugin_id.clone(),
                    audit_context: None,
                    namespace: "pluginConnection".into(),
                    method: "opened".into(),
                    args: serde_json::json!({"instanceId":instance_id,"value":value}),
                });
                self.apply_command_dispatch_result(plugin_id, None, result)
            }
            NativePluginRuntimeDelivery::PreparePush { resolver } => {
                PluginRuntimeIntent::PreparePush { resolver }
            }
            NativePluginRuntimeDelivery::Push {
                plugin_id,
                generation,
                source_action_authority,
                result,
                consumed,
            } => {
                let intent =
                    self.apply_runtime_push(plugin_id, generation, source_action_authority, result);
                let _ = consumed.send(());
                intent
            }
            NativePluginRuntimeDelivery::Activation { plugin_id, result } => {
                self.apply_activation_result(plugin_id, result)
            }
            NativePluginRuntimeDelivery::Deactivation { plugin_id, result } => {
                self.apply_deactivation_result(plugin_id, result)
            }
            NativePluginRuntimeDelivery::CommandDispatch {
                plugin_id,
                audit_context,
                result,
            } => self.apply_command_dispatch_result(plugin_id, audit_context, result),
            NativePluginRuntimeDelivery::EventDispatch {
                plugin_id,
                audit_context,
                result,
            } => self.apply_event_dispatch_result(plugin_id, audit_context, result),
        }
    }

    fn apply_runtime_push(
        &mut self,
        plugin_id: String,
        generation: u64,
        source_action_authority: Option<tokio_util::sync::CancellationToken>,
        result: Result<plugin_runtime::NativePluginRuntimePush, plugin_runtime::PluginError>,
    ) -> PluginRuntimeIntent {
        if !self.active_runtime_plugin_ids.contains(&plugin_id)
            || self.runtime_generations.get(&plugin_id) != Some(&generation)
        {
            return PluginRuntimeIntent::StateChanged;
        }
        let push = match result {
            Ok(push) => push,
            Err(error) => {
                self.start_runtime_deactivation(plugin_id.clone(), RuntimeStop::Failure);
                self.registry_mut()
                    .cleanup_runtime_plugin_contributions(&plugin_id);
                let _ = self
                    .registry_mut()
                    .mark_runtime_error(&plugin_id, native_plugin_runtime_failure_message(error));
                return PluginRuntimeIntent::StateChanged;
            }
        };
        let stale_action = source_action_authority
            .as_ref()
            .is_some_and(|token| token.is_cancelled());
        for message in &push.messages {
            // Connection-scoped registrations and instance revocations have independent owners.
            if stale_action
                && let plugin_runtime::PluginOutboundMessage::RegisterContribution { registration } =
                    message
                && matches!(
                    registration.kind,
                    plugin_runtime::PluginRegistrationKind::Tab
                        | plugin_runtime::PluginRegistrationKind::SidebarPanel
                )
                && registration.metadata.get("connectionId").is_none()
            {
                continue;
            }
            if let Err(error) = self.apply_plugin_message(&plugin_id, Some(generation), message) {
                self.start_runtime_deactivation(plugin_id.clone(), RuntimeStop::Failure);
                self.registry_mut()
                    .cleanup_runtime_plugin_contributions(&plugin_id);
                let _ = self.registry_mut().mark_runtime_error(&plugin_id, error);
                return PluginRuntimeIntent::StateChanged;
            }
        }
        let refresh = if push.messages.iter().all(|message| matches!(message,
            plugin_runtime::PluginOutboundMessage::RegisterContribution { registration }
                if matches!(registration.kind, plugin_runtime::PluginRegistrationKind::Tab | plugin_runtime::PluginRegistrationKind::SidebarPanel)
        )) { PluginRuntimeAdapterRefresh::None } else { PluginRuntimeAdapterRefresh::All };
        PluginRuntimeIntent::ApplyEffects {
            plugin_id,
            audit_context: None,
            source_action_authority,
            effects: push.effects,
            refresh,
        }
    }

    fn apply_activation_result(
        &mut self,
        plugin_id: String,
        result: Result<plugin_runtime::NativePluginRuntimeActivation, plugin_runtime::PluginError>,
    ) -> PluginRuntimeIntent {
        let activation = match result {
            Ok(activation) => activation,
            Err(error) => {
                let message = native_plugin_runtime_failure_message(error);
                let _ = self.registry_mut().mark_runtime_error(&plugin_id, message);
                return PluginRuntimeIntent::StateChanged;
            }
        };

        let plugin_runtime::NativePluginRuntimeActivation {
            plugin_id: activated_plugin_id,
            generation,
            response,
            messages,
            effects,
        } = activation;
        if activated_plugin_id != plugin_id {
            self.start_runtime_deactivation(activated_plugin_id.clone(), RuntimeStop::Failure);
            let _ = self.registry_mut().mark_runtime_error(
                &plugin_id,
                format!(
                    "Runtime activated plugin \"{}\" while loading \"{}\"",
                    activated_plugin_id, plugin_id
                ),
            );
            return PluginRuntimeIntent::StateChanged;
        }

        for message in &messages {
            if let Err(error) = self.apply_plugin_message(&plugin_id, Some(generation), message) {
                self.registry_mut()
                    .cleanup_runtime_plugin_contributions(&plugin_id);
                let _ = self.registry_mut().mark_runtime_error(&plugin_id, error);
                self.start_runtime_deactivation(plugin_id, RuntimeStop::Failure);
                return PluginRuntimeIntent::StateChanged;
            }
        }

        match response.result {
            plugin_runtime::PluginResponseResult::Ok { .. } => {
                let _ = self.registry_mut().mark_runtime_active(&plugin_id);
                self.active_runtime_plugin_ids.insert(plugin_id.clone());
                if self
                    .registry()
                    .discovery_providers()
                    .any(|(id, _)| id == plugin_id)
                {
                    let lifetime = tokio_util::sync::CancellationToken::new();
                    if let Some(old) = self
                        .discovery_lifetimes
                        .insert(plugin_id.clone(), lifetime.clone())
                    {
                        old.cancel();
                    }
                    self.schedule_runtime_pushes(
                        self.runtime_hosts.for_plugin(&plugin_id),
                        lifetime,
                    );
                    self.discovery_catalog_changed = true;
                }
                self.runtime_generations
                    .insert(plugin_id.clone(), generation);
            }
            plugin_runtime::PluginResponseResult::Error { error } => {
                self.registry_mut()
                    .cleanup_runtime_plugin_contributions(&plugin_id);
                let message = native_plugin_runtime_failure_message(error);
                let _ = self.registry_mut().mark_runtime_error(&plugin_id, message);
                self.start_runtime_deactivation(plugin_id.clone(), RuntimeStop::Failure);
            }
        }

        PluginRuntimeIntent::ApplyEffects {
            plugin_id,
            audit_context: None,
            source_action_authority: None,
            effects,
            refresh: PluginRuntimeAdapterRefresh::TerminalHooks,
        }
    }

    fn apply_deactivation_result(
        &mut self,
        plugin_id: String,
        result: Result<plugin_runtime::PluginResponse, plugin_runtime::PluginError>,
    ) -> PluginRuntimeIntent {
        self.active_runtime_plugin_ids.remove(&plugin_id);
        self.runtime_generations.remove(&plugin_id);
        self.registry_mut()
            .cleanup_runtime_plugin_contributions(&plugin_id);
        match result {
            Ok(response) => {
                if let plugin_runtime::PluginResponseResult::Error { error } = response.result {
                    let message = native_plugin_runtime_failure_message(error);
                    self.registry_mut()
                        .record_manager_error(plugin_id.clone(), message);
                }
            }
            Err(error) => {
                let message = native_plugin_runtime_failure_message(error);
                self.registry_mut()
                    .record_manager_error(plugin_id.clone(), message);
            }
        }
        PluginRuntimeIntent::ApplyEffects {
            plugin_id,
            audit_context: None,
            source_action_authority: None,
            effects: Vec::new(),
            refresh: PluginRuntimeAdapterRefresh::All,
        }
    }

    fn apply_command_dispatch_result(
        &mut self,
        plugin_id: String,
        audit_context: Option<oxideterm_audit::AuditContext>,
        result: Result<
            plugin_runtime::NativePluginRuntimeCommandDispatch,
            plugin_runtime::PluginError,
        >,
    ) -> PluginRuntimeIntent {
        let dispatch = match result {
            Ok(dispatch) => dispatch,
            Err(error) => {
                let message = native_plugin_runtime_failure_message(error);
                self.registry_mut().record_manager_error(plugin_id, message);
                return PluginRuntimeIntent::StateChanged;
            }
        };

        let plugin_runtime::NativePluginRuntimeCommandDispatch {
            plugin_id: dispatched_plugin_id,
            command: _command,
            response,
            messages,
            effects,
        } = dispatch;
        if dispatched_plugin_id != plugin_id {
            self.registry_mut().record_manager_error(
                plugin_id,
                NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC.to_string(),
            );
            return PluginRuntimeIntent::StateChanged;
        }

        for message in &messages {
            if let Err(error) = self.apply_plugin_message(&dispatched_plugin_id, None, message) {
                self.registry_mut().record_manager_error(
                    dispatched_plugin_id.clone(),
                    format!("Native plugin command contribution update failed: {error}"),
                );
            }
        }
        if let plugin_runtime::PluginResponseResult::Error { error } = response.result {
            let message = native_plugin_runtime_failure_message(error);
            self.registry_mut()
                .record_manager_error(dispatched_plugin_id.clone(), message);
        }

        PluginRuntimeIntent::ApplyEffects {
            plugin_id: dispatched_plugin_id,
            audit_context,
            source_action_authority: None,
            effects,
            refresh: PluginRuntimeAdapterRefresh::TerminalHooks,
        }
    }

    fn apply_plugin_message(
        &mut self,
        plugin: &str,
        generation: Option<u64>,
        message: &plugin_runtime::PluginOutboundMessage,
    ) -> Result<(), String> {
        // Discovery invalidations also arrive through the generation-tagged process sink.
        // Untagged command/event completions may outlive that process.
        if let plugin_runtime::PluginOutboundMessage::EmitEvent { event } = message
            && event.name == "discovery.instanceInvalidated"
        {
            if let Some(id) =
                self.discovery_instances
                    .invalidate_event(plugin, generation, &event.payload)
            {
                self.runtime_intents
                    .push_back(PluginRuntimeIntent::DiscoveryInstanceInvalidated(
                        id.to_owned(),
                    ));
            }
            return Ok(());
        }
        if let Some(result) = self.connections.apply_message(plugin, message) {
            return result;
        }
        self.registry_mut()
            .apply_runtime_outbound_message(plugin, message)
    }

    fn apply_event_dispatch_result(
        &mut self,
        plugin_id: String,
        audit_context: Option<oxideterm_audit::AuditContext>,
        result: Result<
            plugin_runtime::NativePluginRuntimeEventDispatch,
            plugin_runtime::PluginError,
        >,
    ) -> PluginRuntimeIntent {
        let dispatch = match result {
            Ok(dispatch) => dispatch,
            Err(error) => {
                let message = native_plugin_runtime_failure_message(error);
                self.registry_mut().record_manager_error(plugin_id, message);
                return PluginRuntimeIntent::StateChanged;
            }
        };

        let plugin_runtime::NativePluginRuntimeEventDispatch {
            plugin_id: dispatched_plugin_id,
            event: _event,
            response,
            messages,
            effects,
        } = dispatch;
        if dispatched_plugin_id != plugin_id {
            self.registry_mut().record_manager_error(
                plugin_id,
                NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC.to_string(),
            );
            return PluginRuntimeIntent::StateChanged;
        }

        for message in &messages {
            if let Err(error) = self.apply_plugin_message(&dispatched_plugin_id, None, message) {
                self.registry_mut().record_manager_error(
                    dispatched_plugin_id.clone(),
                    format!("Native plugin event contribution update failed: {error}"),
                );
            }
        }
        if let plugin_runtime::PluginResponseResult::Error { error } = response.result {
            let message = native_plugin_runtime_failure_message(error);
            self.registry_mut()
                .record_manager_error(dispatched_plugin_id.clone(), message);
        }

        PluginRuntimeIntent::ApplyEffects {
            plugin_id: dispatched_plugin_id,
            audit_context,
            source_action_authority: None,
            effects,
            refresh: PluginRuntimeAdapterRefresh::TerminalInputInterceptors,
        }
    }

    fn schedule_manager_delivery(&self, cx: &mut Context<Self>) {
        let delivery_wake = self.manager_delivery_tx.wake();
        let release_wake = delivery_wake.clone();
        cx.on_release(move |_, _| {
            // The entity release path stops this waiter and aborts its package producer.
            release_wake.stop();
        })
        .detach();
        cx.spawn(async move |entity, cx| {
            loop {
                delivery_wake.wait().await;
                let should_drain = delivery_wake.take();
                let stopped = delivery_wake.is_stopped();
                if should_drain {
                    let backlog_remaining = entity
                        .update(cx, |entity, cx| entity.drain_manager_deliveries(cx))
                        .unwrap_or(false);
                    if backlog_remaining {
                        delivery_wake.mark();
                    }
                }
                if stopped {
                    break;
                }
            }
        })
        .detach();
    }

    fn schedule_runtime_request_delivery(&self, cx: &mut Context<Self>) {
        let request_wake = self.runtime_request_wake.clone();
        let release_wake = request_wake.clone();
        cx.on_release(move |_, _| {
            // The entity owns this waiter for the full workspace lifetime.
            release_wake.stop();
        })
        .detach();
        cx.spawn(async move |_entity, cx| {
            loop {
                request_wake.wait().await;
                let should_deliver = request_wake.take();
                let stopped = request_wake.is_stopped();
                if should_deliver {
                    let _ = _entity.update(cx, |_entity, cx| {
                        cx.emit(PluginWorkspaceEvent::RuntimeRequestsReady);
                    });
                }
                if stopped {
                    break;
                }
            }
        })
        .detach();
    }

    fn schedule_oxide_import_delivery(&self, cx: &mut Context<Self>) {
        let delivery_wake = self.oxide_import_delivery_tx.wake();
        let release_wake = delivery_wake.clone();
        cx.on_release(move |_, _| {
            // Workspace release stops only foreground delivery; an in-flight
            // import still owns and erases its password inside the worker.
            release_wake.stop();
        })
        .detach();
        cx.spawn(async move |entity, cx| {
            loop {
                delivery_wake.wait().await;
                let should_drain = delivery_wake.take();
                let stopped = delivery_wake.is_stopped();
                if should_drain {
                    let backlog_remaining = entity
                        .update(cx, |entity, cx| entity.drain_oxide_import_deliveries(cx))
                        .unwrap_or(false);
                    if backlog_remaining {
                        delivery_wake.mark();
                    }
                }
                if stopped {
                    break;
                }
            }
        })
        .detach();
    }

    fn drain_oxide_import_deliveries(&mut self, cx: &mut Context<Self>) -> bool {
        let drain = delivery::drain_channel(
            &self.oxide_import_delivery_rx,
            delivery::USER_ACTION_DELIVERY_BUDGET,
        );
        let mut added_intent = false;
        for delivery in drain.items {
            match delivery {
                NativePluginOxideImportWorkerMessage::Progress {
                    operation_id,
                    stage,
                    current,
                    total,
                } => {
                    let Some(context) = self.oxide_import_contexts.get(&operation_id) else {
                        continue;
                    };
                    let Some(registration_id) = context.progress_registration_id.as_ref() else {
                        continue;
                    };
                    self.oxide_import_intents
                        .push_back(PluginOxideImportIntent::Progress {
                            plugin_id: Arc::clone(&context.plugin_id),
                            registration_id: Arc::clone(registration_id),
                            value:
                                oxideterm_plugin_host_api::sync::native_plugin_sync_progress_value(
                                    "Importing .oxide",
                                    &stage,
                                    current,
                                    total,
                                    false,
                                ),
                        });
                    added_intent = true;
                }
                NativePluginOxideImportWorkerMessage::Done {
                    operation_id,
                    result,
                } => {
                    let Some(context) = self.oxide_import_contexts.remove(&operation_id) else {
                        continue;
                    };
                    self.oxide_import_intents
                        .push_back(PluginOxideImportIntent::Complete {
                            plugin_id: context.plugin_id,
                            progress_registration_id: context.progress_registration_id,
                            request_id: context.request_id,
                            result,
                            options: context.options,
                            response_tx: context.response_tx,
                        });
                    added_intent = true;
                }
            }
        }
        if added_intent {
            cx.emit(PluginWorkspaceEvent::OxideImportIntentsReady);
            cx.notify();
        }
        drain.outcome.backlog_remaining
    }

    fn drain_manager_deliveries(&mut self, cx: &mut Context<Self>) -> bool {
        let drain = delivery::drain_channel(
            &self.manager_delivery_rx,
            delivery::USER_ACTION_DELIVERY_BUDGET,
        );
        if !drain.items.is_empty() {
            if drain.items.iter().any(|delivery| {
                matches!(
                    delivery,
                    plugin_manager::NativePluginManagerDelivery::Install { .. }
                        | plugin_manager::NativePluginManagerDelivery::LocalPackageInspected { .. }
                        | plugin_manager::NativePluginManagerDelivery::LocalPackageInstalled { .. }
                        | plugin_manager::NativePluginManagerDelivery::CheckUpdates(_)
                )
            }) {
                self.manager_operation_in_flight = false;
            }
            if drain.items.iter().any(|delivery| {
                matches!(
                    delivery,
                    plugin_manager::NativePluginManagerDelivery::Install { .. }
                        | plugin_manager::NativePluginManagerDelivery::LocalPackageInstalled { .. }
                )
            }) {
                self.remote_desktop_install_pending.clear();
            }
            self.manager_deliveries.extend(drain.items);
            cx.emit(PluginWorkspaceEvent::ManagerDeliveryReady);
            cx.notify();
        }
        drain.outcome.backlog_remaining
    }
}

impl gpui::EventEmitter<PluginWorkspaceEvent> for PluginWorkspaceEntity {}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;

    struct AuditKeys;

    #[gpui::test]
    fn catalog_history_delivery_keeps_the_current_snapshot_and_page(cx: &mut TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let settings = directory.path().join("settings.json");
        let plugin_dir = plugin_host::native_plugins_dir(&settings).join("com.example.demo");
        std::fs::create_dir_all(&plugin_dir).unwrap();
        std::fs::write(
            plugin_dir.join("plugin.json"),
            r#"{"id":"com.example.demo","name":"Demo","version":"1.0.0"}"#,
        )
        .unwrap();
        let runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap(),
        );
        let entity = cx.new(|cx| {
            PluginWorkspaceEntity::new(
                runtime,
                plugin_host::NativePluginRegistry::discover(&settings),
                cx,
            )
        });
        let summary: plugin_host::NativePluginRegistryEntry = serde_json::from_value(serde_json::json!({
            "id":"com.example.demo", "name":"Demo", "version":"1.0.0", "engines":{"oxideterm":">=2.0.0"},
            "history":{"downloadUrl":"https://example.com/history.json", "checksum":format!("sha256:{}", "a".repeat(64)), "size":100}
        })).unwrap();
        let mut previous = summary.clone();
        previous.history.as_mut().unwrap().checksum = format!("sha256:{}", "b".repeat(64));
        let mut history = summary.clone();
        history.packages = vec![serde_json::from_value(serde_json::json!({
            "target":"any", "downloadUrl":"https://example.com/demo-1.zip", "checksum":"c".repeat(64), "size":128
        })).unwrap()];
        history.releases =
            vec![serde_json::from_value(serde_json::json!({
            "version":"1.0.0", "engines":{"oxideterm":">=2.0.0"}, "packages":history.packages
        })).unwrap()];
        entity.update(cx, |entity, cx| {
            let catalog = plugin_host::NativePluginRegistryIndex {
                version: 2,
                plugins: vec![summary.clone()],
            };
            plugin_host::NativePluginRegistry::cache_official_catalog(&settings, &catalog).unwrap();
            entity.compatibility_refresh_pending = true;
            entity.apply_manager_delivery(
                plugin_manager::NativePluginManagerDelivery::LoadMarketplace(Some(catalog)),
                &settings,
                &I18n::new(Locale::En),
                cx,
            );
            assert!(entity.manager_state.marketplace_entries.is_empty());
            assert_eq!(
                entity.manager_state.marketplace_load_state,
                plugin_manager::NativePluginMarketplaceLoadState::Cached
            );
            let catalog = plugin_host::NativePluginRegistry::cached_official_catalog(
                &settings,
                std::slice::from_ref(&summary.id),
            )
            .unwrap()
            .unwrap();
            entity.manager_state.active_tab = plugin_manager::NativePluginManagerTab::Marketplace;
            entity.apply_manager_delivery(
                plugin_manager::NativePluginManagerDelivery::LoadMarketplace(Some(catalog)),
                &settings,
                &I18n::new(Locale::En),
                cx,
            );
            assert_eq!(entity.manager_state.marketplace_entries, [summary.clone()]);
            entity.manager_state.history_page_ids = vec![summary.id.clone()];
            entity
                .manager_state
                .pending_histories
                .insert(summary.id.clone());
            entity.apply_manager_delivery(
                plugin_manager::NativePluginManagerDelivery::CatalogHistories {
                    expected: vec![previous],
                    results: vec![(summary.id.clone(), Err("stale failure".into()))],
                },
                &settings,
                &I18n::new(Locale::En),
                cx,
            );
            assert_eq!(
                entity.manager_state.marketplace_entries[0].history,
                summary.history
            );
            assert!(entity.manager_state.pending_histories.contains(&summary.id));
            assert!(entity.manager_state.failed_histories.is_empty());
            entity.manager_state.history_page_ids.clear();
            entity.apply_manager_delivery(
                plugin_manager::NativePluginManagerDelivery::CatalogHistories {
                    expected: vec![summary.clone()],
                    results: vec![(summary.id.clone(), Ok(history.clone()))],
                },
                &settings,
                &I18n::new(Locale::En),
                cx,
            );
            assert!(entity.manager_state.marketplace_entries[0].history_pending());
            entity.manager_state.history_page_ids = vec![summary.id.clone()];
            entity.apply_manager_delivery(
                plugin_manager::NativePluginManagerDelivery::CatalogHistories {
                    expected: vec![summary.clone()],
                    results: vec![(summary.id.clone(), Ok(history.clone()))],
                },
                &settings,
                &I18n::new(Locale::En),
                cx,
            );
            assert_eq!(
                entity.manager_state.marketplace_entries[0].packages[0].download_url,
                "https://example.com/demo-1.zip"
            );
            assert!(!entity.manager_state.pending_histories.contains(&summary.id));
            let mut uninstalled = history;
            uninstalled.id = "com.example.other".into();
            entity.manager_state.marketplace_entries.push(uninstalled);
            entity.start_catalog_history_load(Vec::new());
            assert_eq!(
                entity.manager_state.marketplace_entries[0].packages[0].download_url,
                "https://example.com/demo-1.zip"
            );
            assert!(entity.manager_state.marketplace_entries[1].history_pending());
        });
    }

    impl oxideterm_audit::AuditKeyProvider for AuditKeys {
        fn load(&self, _: &str) -> Result<Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            Ok(Zeroizing::new(vec![4; 32]))
        }

        fn create(&self, id: &str) -> Result<Zeroizing<Vec<u8>>, oxideterm_audit::AuditError> {
            self.load(id)
        }
    }

    #[gpui::test]
    fn remote_desktop_updates_and_removal_gate_only_the_target_provider(cx: &mut TestAppContext) {
        use oxideterm_remote_desktop::RemoteDesktopProtocol::{Rdp, Vnc};
        use sha2::Digest;
        let directory = tempfile::tempdir().unwrap();
        let settings = directory.path().join("settings.json");
        let root = plugin_host::native_plugins_dir(&settings);
        for protocol in ["rdp", "vnc"] {
            let plugin = root.join(format!("com.example.{protocol}"));
            std::fs::create_dir_all(plugin.join("bin")).unwrap();
            std::fs::write(plugin.join("bin/helper"), b"fixture").unwrap();
            let manifest = serde_json::json!({
                "id": format!("com.example.{protocol}"), "name": protocol, "version": "0.1.0",
                "runtime": {"kind": "remote-desktop", "entry": "bin/helper"},
                "engines": {"oxideterm": ">=2.2.1"},
                "contributes": {"remoteDesktop": {"protocol": protocol, "protocolVersion": 1}},
            });
            std::fs::write(plugin.join("plugin.json"), manifest.to_string()).unwrap();
        }
        let mut registry = plugin_host::NativePluginRegistry::discover(&settings);
        for id in ["com.example.rdp", "com.example.vnc"] {
            registry.set_plugin_enabled(id, true).unwrap();
        }
        let runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap(),
        );
        let entity = cx.new(|cx| PluginWorkspaceEntity::new(runtime.clone(), registry, cx));
        let bytes = b"invalid replacement archive".to_vec();
        let checksum = format!("{:x}", sha2::Sha256::digest(&bytes));
        let receiver = entity
            .update(cx, |entity, _| {
                entity.start_managed_package_install(
                    settings.clone(),
                    "com.example.vnc".into(),
                    checksum,
                    Zeroizing::new(bytes),
                    true,
                    tokio_util::sync::CancellationToken::new(),
                    Vec::new(),
                )
            })
            .unwrap();
        assert_eq!(
            cx.read(|cx| entity
                .read(cx)
                .remote_desktop_providers()
                .into_iter()
                .map(|provider| provider.id)
                .collect::<Vec<_>>()),
            ["com.example.rdp"]
        );
        assert!(runtime.block_on(receiver).unwrap().is_err());
        cx.read(|cx| {
            assert!(entity.read(cx).remote_desktop_plugin_enabled(Rdp));
            assert!(!entity.read(cx).remote_desktop_plugin_enabled(Vnc));
        });
        entity.update(cx, |entity, cx| {
            entity.finish_managed_package_install(&settings, false, cx)
        });
        cx.read(|cx| assert!(entity.read(cx).remote_desktop_plugin_enabled(Vnc)));
        assert_eq!(
            cx.read(|cx| entity
                .read(cx)
                .remote_desktop_providers()
                .into_iter()
                .map(|provider| provider.id)
                .collect::<Vec<_>>()),
            ["com.example.rdp", "com.example.vnc"]
        );
        let mut removal = entity.update(cx, |entity, cx| {
            entity.begin_remote_desktop_removal("com.example.vnc");
            assert!(entity.manager_operation_in_flight());
            // Re-enabling while shutdown is pending must not launch the executable
            // that the removal task is about to delete.
            entity
                .set_plugin_enabled("com.example.vnc", true, cx)
                .unwrap();
            assert!(entity.remote_desktop_plugin_enabled(Rdp));
            assert!(!entity.remote_desktop_plugin_enabled(Vnc));
            assert_eq!(
                entity
                    .remote_desktop_providers()
                    .into_iter()
                    .map(|provider| provider.id)
                    .collect::<Vec<_>>(),
                ["com.example.rdp"]
            );
            entity.start_plugin_uninstall("com.example.vnc".into(), false, Vec::new(), cx)
        });
        cx.run_until_parked();
        assert_eq!(removal.try_recv().unwrap(), Ok(()));
        cx.read(|cx| {
            let entity = entity.read(cx);
            assert!(!entity.manager_operation_in_flight());
            assert_eq!(
                entity
                    .remote_desktop_providers()
                    .into_iter()
                    .map(|provider| provider.id)
                    .collect::<Vec<_>>(),
                ["com.example.rdp"]
            );
        });
        assert!(!root.join("com.example.vnc").exists());
        assert_eq!(
            std::fs::read(root.join("com.example.rdp/bin/helper")).unwrap(),
            b"fixture"
        );
    }

    #[gpui::test]
    fn install_queue_serializes_requests_and_continues_after_failure(cx: &mut TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let settings = directory.path().join("settings.json");
        let runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap(),
        );
        let entity = cx.new(|cx| {
            PluginWorkspaceEntity::new(
                runtime.clone(),
                plugin_host::NativePluginRegistry::default(),
                cx,
            )
        });
        let request = |id: &str| plugin_manager::NativePluginInstallRequest {
            expected_id: Some(id.into()),
            download_url: Zeroizing::new("invalid URL containing synthetic-secret".into()),
            checksum: Some(
                "sha256:0000000000000000000000000000000000000000000000000000000000000000".into(),
            ),
            overwrite: false,
        };
        let wake = entity.update(cx, |entity, _| {
            assert!(
                entity
                    .manager_state
                    .enqueue_install(request("com.example.first"))
            );
            assert!(
                entity
                    .manager_state
                    .enqueue_install(request("com.example.cancelled"))
            );
            assert!(
                entity
                    .manager_state
                    .enqueue_install(request("com.example.next"))
            );
            assert!(
                !entity
                    .manager_state
                    .enqueue_install(request("com.example.first"))
            );
            let first = entity.take_next_package_install().unwrap();
            assert_eq!(first.expected_id.as_deref(), Some("com.example.first"));
            assert!(entity.start_package_install(
                settings.clone(),
                first.expected_id,
                first.download_url,
                first.checksum,
                first.overwrite,
                Vec::new()
            ));
            assert!(entity.take_next_package_install().is_none());
            assert!(
                !entity
                    .manager_state
                    .enqueue_install(request("com.example.first"))
            );
            assert!(entity.plugin_change_in_flight("com.example.first"));
            assert!(!entity.plugin_change_in_flight("com.example.unrelated"));
            entity
                .manager_state
                .cancel_queued_install(Some("com.example.cancelled"));
            entity.manager_delivery_tx.wake()
        });
        // Wait for the actual installer result, without a network server or timing sleeps.
        runtime.block_on(async {
            tokio::time::timeout(Duration::from_secs(5), wake.wait())
                .await
                .unwrap();
        });
        // The test consumed the producer notification; use the normal foreground drain.
        entity.update(cx, |entity, cx| {
            entity.drain_manager_deliveries(cx);
        });
        cx.run_until_parked();
        entity.update(cx, |entity, cx| {
            assert!(entity.take_next_package_install().is_none(), "Apply the result before starting another install");
            entity.apply_manager_deliveries(&settings, &I18n::new(Locale::En), cx);
            assert_eq!(entity.manager_state.failed_install_ids, HashSet::from(["com.example.first".into()]));
            assert!(matches!(&entity.manager_state.operation_status, plugin_manager::NativePluginManagerOperationStatus::Error(message) if message == "Install failed"));
            let next = entity.take_next_package_install().unwrap();
            assert_eq!(next.expected_id.as_deref(), Some("com.example.next"));
            assert!(entity.take_next_package_install().is_none());
            entity.manager_state.enqueue_install(request("com.example.after-conflict"));
            entity.manager_state.pending_overwrite = Some(plugin_manager::NativePluginPendingOverwrite {
                plugin_id: "com.example.conflict".into(), expected_id: None,
                download_url: Zeroizing::new("https://example.invalid/?token=synthetic-secret".into()), checksum: None,
            });
            assert!(entity.take_next_package_install().is_none());
            entity.manager_state.pending_overwrite = None;
            assert_eq!(entity.take_next_package_install().unwrap().expected_id.as_deref(), Some("com.example.after-conflict"));
            entity.manager_state.enqueue_install(request("com.example.shutdown"));
            entity.begin_release_shutdown();
            assert!(entity.manager_state.install_queue.is_empty());
            assert!(entity.take_next_package_install().is_none());
        });
    }

    #[gpui::test]
    fn manager_operation_and_delivery_are_entity_owned(cx: &mut TestAppContext) {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("plugin entity test runtime"),
        );
        let entity = cx.new(|cx| {
            PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
        });
        let delivery_tx = entity.update(cx, |entity, _cx| {
            entity.manager_operation_in_flight = true;
            entity.manager_delivery_tx.clone()
        });
        delivery_tx
            .send(
                plugin_manager::NativePluginManagerDelivery::CatalogHistories {
                    expected: Vec::new(),
                    results: Vec::new(),
                },
            )
            .unwrap();
        cx.run_until_parked();
        entity.update(cx, |entity, cx| {
            entity.apply_manager_deliveries(Path::new(""), &I18n::new(Locale::En), cx);
            assert!(
                entity.manager_operation_in_flight(),
                "History loading must not release the installer gate"
            );
        });
        delivery_tx
            .send(plugin_manager::NativePluginManagerDelivery::CheckUpdates(
                Some(Vec::new()),
            ))
            .expect("manager delivery");

        cx.run_until_parked();

        entity.update(cx, |entity, _cx| {
            assert!(!entity.manager_operation_in_flight());
            let i18n = I18n::new(Locale::En);
            assert!(
                !entity
                    .apply_manager_deliveries(std::path::Path::new(""), &i18n, _cx)
                    .0
            );
            assert!(entity.manager_deliveries.is_empty());
            assert!(matches!(
                entity.manager_state().operation_status,
                plugin_manager::NativePluginManagerOperationStatus::Success(_)
            ));
            entity.compatibility_refresh_pending = true;
            entity.manager_state.marketplace_load_state =
                plugin_manager::NativePluginMarketplaceLoadState::Loading;
            entity
                .manager_delivery_tx
                .send(plugin_manager::NativePluginManagerDelivery::LoadMarketplace(None))
                .unwrap();
        });
        cx.run_until_parked();
        entity.update(cx, |entity, _cx| {
            // Offline completion must release startup so cached compatible plugins can activate.
            assert!(
                entity
                    .apply_manager_deliveries(std::path::Path::new(""), &I18n::new(Locale::En), _cx)
                    .0
            );
            assert!(!entity.compatibility_refresh_pending);
            assert!(!entity.manager_operation_in_flight());
            assert!(matches!(
                entity.manager_state.marketplace_load_state,
                plugin_manager::NativePluginMarketplaceLoadState::Failed
            ));
        });
    }

    #[gpui::test]
    fn declarative_ui_control_and_surface_cleanup_are_entity_owned(cx: &mut TestAppContext) {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("plugin entity test runtime"),
        );
        let entity = cx.new(|cx| {
            PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
        });
        let control: plugin_host::NativePluginDeclarativeUiControl =
            serde_json::from_value(serde_json::json!({
                "kind": "password",
                "id": "credential",
                "value": "entity-owned-secret"
            }))
            .expect("password control");

        entity.update(cx, |entity, _cx| {
            let ui = entity.ui_state_mut();
            let render_generation = ui.begin_surface_render();
            let key = ui.sync_control(
                plugin_ui::NativePluginUiControlContext {
                    plugin_id: "plugin.test".to_string(),
                    surface_kind: "tab".to_string(),
                    surface_id: "settings".to_string(),
                    section_id: "root".to_string(),
                    control_id: "credential".to_string(),
                    control_kind: "password".to_string(),
                },
                &control,
                render_generation,
            );
            ui.focused_input = Some(key);
            ui.open_select = Some(key);
            assert_eq!(ui.text(key), Some("entity-owned-secret"));

            let empty_generation = ui.begin_surface_render();
            ui.finish_surface_render("plugin.test", "tab", "settings", empty_generation);
            assert!(ui.context(key).is_none());
            assert!(ui.focused_input.is_none());
            assert!(ui.open_select.is_none());
        });

        entity.update(cx, |entity, _cx| {
            let render_generation = entity.ui_state_mut().begin_surface_render();
            let key = entity.ui_state_mut().sync_control(
                plugin_ui::NativePluginUiControlContext {
                    plugin_id: "plugin.test".to_string(),
                    surface_kind: "sidebarPanel".to_string(),
                    surface_id: "settings".to_string(),
                    section_id: "root".to_string(),
                    control_id: "credential".to_string(),
                    control_kind: "password".to_string(),
                },
                &control,
                render_generation,
            );
            entity.manager_state_mut().active_sidebar_panel =
                Some(plugin_ui::NativePluginSidebarPanelSelection {
                    plugin_id: "plugin.test".to_string(),
                    panel_id: "settings".to_string(),
                });
            entity.select_sidebar_panel(plugin_ui::NativePluginSidebarPanelSelection {
                plugin_id: "plugin.other".to_string(),
                panel_id: "overview".to_string(),
            });
            assert!(entity.ui_state().context(key).is_none());
        });
    }

    #[gpui::test]
    fn runtime_requests_and_confirm_lifecycle_are_entity_owned(cx: &mut TestAppContext) {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("plugin entity test runtime"),
        );
        let entity = cx.new(|cx| {
            PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
        });
        let senders = entity.read_with(cx, |entity, _cx| entity.runtime_request_senders());
        let (first_confirm_tx, first_confirm_rx) = std::sync::mpsc::channel();
        let (second_confirm_tx, _second_confirm_rx) = std::sync::mpsc::channel();
        let (terminal_response_tx, _terminal_response_rx) = std::sync::mpsc::channel();
        let (sync_response_tx, _sync_response_rx) = std::sync::mpsc::channel();

        senders
            .confirm
            .send(NativePluginConfirmRequest {
                plugin_id: "plugin.test".to_string(),
                request_id: "confirm-first".to_string(),
                title: "First".to_string(),
                description: "First request".to_string(),
                response_tx: first_confirm_tx,
            })
            .expect("first confirm request");
        senders
            .confirm
            .send(NativePluginConfirmRequest {
                plugin_id: "plugin.test".to_string(),
                request_id: "confirm-second".to_string(),
                title: "Second".to_string(),
                description: "Second request".to_string(),
                response_tx: second_confirm_tx,
            })
            .expect("second confirm request");
        senders
            .terminal
            .send(NativePluginTerminalRequest {
                plugin_id: "plugin.test".to_string(),
                request_id: "terminal-clear".to_string(),
                action: NativePluginTerminalAction::ClearBuffer {
                    node_id: "node-test".to_string(),
                },
                response_tx: terminal_response_tx,
            })
            .expect("terminal request");
        senders
            .sync
            .send(NativePluginSyncRequest {
                request_id: "sync-progress".to_string(),
                action: NativePluginSyncAction::ReportProgress {
                    plugin_id: "plugin.test".to_string(),
                    registration_id: "progress-test".to_string(),
                    value: serde_json::json!({"current": 1}),
                },
                response_tx: sync_response_tx,
            })
            .expect("sync request");
        entity.update(cx, |entity, _cx| {
            entity.enqueue_product_ui_effect(NativePluginProductUiEffect {
                plugin_id: "plugin.test".to_string(),
                audit_context: None,
                namespace: "connections".to_string(),
                method: "connect".to_string(),
                args: serde_json::json!({"connectionId": "connection-test"}),
            });
        });

        cx.run_until_parked();

        entity.update(cx, |entity, _cx| {
            assert!(entity.promote_confirm_request());
            assert!(entity.confirm_dialog().is_some());
            let generation = entity
                .begin_confirm_exit(true)
                .expect("visible confirm generation");
            assert!(entity.finish_confirm_exit(generation));
            assert!(entity.confirm_dialog().is_some());

            let terminal_requests = entity.take_terminal_requests();
            assert_eq!(terminal_requests.items.len(), 1);
            assert!(!terminal_requests.outcome.backlog_remaining);

            let sync_requests = entity.take_sync_requests();
            assert_eq!(sync_requests.items.len(), 1);
            assert!(!sync_requests.outcome.backlog_remaining);

            let (product_effects, product_backlog) = entity.take_product_ui_effects();
            assert_eq!(product_effects.len(), 1);
            assert!(!product_backlog);
        });
        assert_eq!(first_confirm_rx.try_recv(), Ok(true));
    }

    #[cfg(unix)]
    #[gpui::test]
    fn cancelled_connection_open_releases_the_provider_resource(cx: &mut TestAppContext) {
        use std::os::unix::fs::PermissionsExt;
        let directory = tempfile::tempdir().unwrap();
        let executable = directory.path().join("provider");
        std::fs::write(&executable, r##"#!/bin/sh
read request
printf '%s\n' '{"protocolVersion":1,"requestId":"activate:example.provider","payload":{"requestId":"activate:example.provider","result":{"status":"ok","value":null}}}'
read request
printf '%s' "$request" > opened.tmp
mv opened.tmp opened.json
while [ ! -f release ]; do sleep 0.01; done
printf '%s\n' '{"protocolVersion":1,"requestId":"command:example.provider:connection.open","payload":{"requestId":"command:example.provider:connection.open","result":{"status":"ok","value":{"kind":"workbench","schema":{"controls":[{"kind":"markdown","text":"Ready"}]}}}}}'
read request
printf '%s' "$request" > closed.tmp
mv closed.tmp closed.json
printf '%s\n' '{"protocolVersion":1,"requestId":"command:example.provider:connection.close","payload":{"requestId":"command:example.provider:connection.close","result":{"status":"ok","value":null}}}'
read request
"##).unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        let runtime = Arc::new(
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap(),
        );
        let entity = cx.new(|cx| {
            PluginWorkspaceEntity::new(
                runtime.clone(),
                plugin_host::NativePluginRegistry::default(),
                cx,
            )
        });
        let host = entity.read_with(cx, |entity, _| {
            entity.runtime_hosts.for_plugin("example.provider")
        });
        let manifest = serde_json::from_value(serde_json::json!({"id":"example.provider","name":"Test provider","version":"1.0.0","runtime":{"kind":"process","entry":"provider"}})).unwrap();
        let activation = runtime.block_on(async {
            host.lock()
                .await
                .activate_process_plugin(
                    manifest,
                    directory.path().into(),
                    "provider".into(),
                    Default::default(),
                    Duration::from_secs(5),
                )
                .await
                .unwrap()
        });
        let cancel = tokio_util::sync::CancellationToken::new();
        entity.update(cx, |entity, _| {
            entity.apply_activation_result("example.provider".into(), Ok(activation));
            entity.start_connection_open(
                "example.provider".into(),
                "one".into(),
                serde_json::json!({"instanceId":"one"}),
                cancel.clone(),
                Arc::new(|_, _, _, _| None),
            );
        });
        let wait_for = |file: &str| {
            let path = directory.path().join(file);
            runtime.block_on(async {
                tokio::time::timeout(Duration::from_secs(5), async {
                    while !path.exists() {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                })
                .await
                .unwrap();
            });
            serde_json::from_slice::<serde_json::Value>(&std::fs::read(path).unwrap()).unwrap()
        };
        let opened = wait_for("opened.json");
        assert_eq!(opened["payload"]["kind"]["args"]["instanceId"], "one");
        cancel.cancel();
        std::fs::write(directory.path().join("release"), b"").unwrap();
        let closed = wait_for("closed.json");
        assert_eq!(closed["payload"]["kind"]["command"], "connection.close");
        assert_eq!(
            closed["payload"]["kind"]["args"],
            serde_json::json!({"instanceId":"one"})
        );
        runtime.block_on(async {
            host.lock()
                .await
                .deactivate_plugin("example.provider")
                .await
                .unwrap();
        });
    }

    #[gpui::test]
    fn runtime_push_delivery_rejects_retired_instances(cx: &mut TestAppContext) {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap(),
        );
        let entity = cx.new(|cx| {
            PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
        });
        entity.update(cx, |entity, _| {
            let id = "plugin.push".to_string();
            entity.active_runtime_plugin_ids.insert(id.clone());
            entity.runtime_generations.insert(id.clone(), 2);
            for generation in [1, 2] {
                let (consumed, mut receipt) = tokio::sync::oneshot::channel();
                let event = plugin_runtime::PluginEvent {
                    name: "plugin.push.message".into(),
                    payload: serde_json::json!({"topic":"devices/status", "body":"ready"}),
                };
                let intent = entity.apply_runtime_delivery(NativePluginRuntimeDelivery::Push {
                    plugin_id: id.clone(),
                    generation,
                    source_action_authority: None,
                    consumed,
                    result: Ok(plugin_runtime::NativePluginRuntimePush {
                        messages: Vec::new(),
                        effects: vec![plugin_runtime::PluginOutboundEffect::Event(event.clone())],
                    }),
                });
                assert_eq!(receipt.try_recv(), Ok(()));
                if generation == 1 {
                    assert!(matches!(intent, PluginRuntimeIntent::StateChanged));
                } else {
                    let PluginRuntimeIntent::ApplyEffects {
                        plugin_id, effects, ..
                    } = intent
                    else {
                        panic!("current runtime must deliver its event")
                    };
                    assert_eq!(plugin_id, id);
                    assert_eq!(
                        effects,
                        vec![plugin_runtime::PluginOutboundEffect::Event(event)]
                    );
                }
            }
        });
    }

    #[gpui::test]
    fn runtime_delivery_is_entity_owned_and_redacts_plugin_error_text(cx: &mut TestAppContext) {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("plugin entity test runtime"),
        );
        let entity = cx.new(|cx| {
            PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
        });
        let delivery_tx = entity.read_with(cx, |entity, _cx| entity.runtime_delivery_tx.clone());
        let sensitive_marker = "token=must-not-reach-diagnostics";
        delivery_tx
            .send(NativePluginRuntimeDelivery::CommandDispatch {
                plugin_id: "plugin.test".to_string(),
                audit_context: None,
                result: Err(plugin_runtime::PluginError::runtime(
                    "command_failed",
                    sensitive_marker,
                )),
            })
            .expect("runtime delivery");

        cx.run_until_parked();

        entity.update(cx, |entity, _cx| {
            assert!(matches!(
                entity.take_runtime_intents().pop_front(),
                Some(PluginRuntimeIntent::StateChanged)
            ));
            let diagnostic = entity
                .registry()
                .diagnostics()
                .last()
                .expect("sanitized runtime diagnostic");
            assert_eq!(diagnostic.message, NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC);
            assert!(!diagnostic.message.contains(sensitive_marker));
        });
    }

    #[gpui::test]
    fn deactivation_releases_entity_runtime_ownership_and_refreshes_adapters(
        cx: &mut TestAppContext,
    ) {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("plugin entity test runtime"),
        );
        let entity = cx.new(|cx| {
            PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
        });

        entity.update(cx, |entity, _cx| {
            let plugin_id = "plugin.test".to_string();
            entity.active_runtime_plugin_ids.insert(plugin_id.clone());
            let intent = entity.apply_deactivation_result(
                plugin_id.clone(),
                Err(plugin_runtime::PluginError::runtime(
                    "deactivate_failed",
                    "credential-like runtime text",
                )),
            );

            assert!(!entity.active_runtime_plugin_ids.contains(&plugin_id));
            assert!(matches!(
                intent,
                PluginRuntimeIntent::ApplyEffects {
                    refresh: PluginRuntimeAdapterRefresh::All,
                    ..
                }
            ));
            assert_eq!(
                entity
                    .registry()
                    .diagnostics()
                    .last()
                    .expect("deactivation diagnostic")
                    .message,
                NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC
            );
        });
    }

    #[gpui::test]
    fn oxide_import_progress_and_completion_are_entity_owned(cx: &mut TestAppContext) {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("plugin entity test runtime"),
        );
        let entity = cx.new(|cx| {
            PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
        });
        let (response_tx, _response_rx) = std::sync::mpsc::channel();
        let delivery_tx = entity.update(cx, |entity, _cx| {
            entity.oxide_import_contexts.insert(
                7,
                PluginOxideImportContext {
                    plugin_id: Arc::from("plugin.test"),
                    progress_registration_id: Some(Arc::from("import-progress")),
                    request_id: "import-request".to_string(),
                    options: NativePluginOxidePostImportOptions {
                        import_app_settings: false,
                        selected_app_settings_sections: None,
                        import_plugin_settings: false,
                        selected_plugin_ids: None,
                        import_quick_commands: false,
                        quick_command_strategy: oxideterm_plugin_host_api::sync::
                            NativePluginQuickCommandImportStrategy::Rename,
                    },
                    response_tx,
                },
            );
            entity.oxide_import_delivery_tx.clone()
        });
        delivery_tx
            .send(NativePluginOxideImportWorkerMessage::Progress {
                operation_id: 7,
                stage: "connections".to_string(),
                current: 1,
                total: 2,
            })
            .expect("oxide progress delivery");
        delivery_tx
            .send(NativePluginOxideImportWorkerMessage::Done {
                operation_id: 7,
                result: Err(()),
            })
            .expect("oxide completion delivery");

        cx.run_until_parked();

        entity.update(cx, |entity, _cx| {
            let mut intents = entity.take_oxide_import_intents();
            assert!(matches!(
                intents.pop_front(),
                Some(PluginOxideImportIntent::Progress {
                    plugin_id,
                    registration_id,
                    ..
                }) if plugin_id.as_ref() == "plugin.test"
                    && registration_id.as_ref() == "import-progress"
            ));
            assert!(matches!(
                intents.pop_front(),
                Some(PluginOxideImportIntent::Complete {
                    request_id,
                    result: Err(()),
                    ..
                }) if request_id == "import-request"
            ));
            assert!(entity.oxide_import_contexts.is_empty());
        });
    }

    #[gpui::test]
    fn hidden_plugin_manager_keeps_runtime_and_reliable_deliveries_alive(cx: &mut TestAppContext) {
        let audit_dir = tempfile::tempdir().unwrap();
        oxideterm_audit::AuditStore::open(&audit_dir.path().join("audit.db"), &AuditKeys)
            .unwrap()
            .set_policy(oxideterm_audit::AuditPolicy {
                enabled: true,
                ..Default::default()
            })
            .unwrap();
        let audit_service = oxideterm_audit::AuditService::with_key_provider(
            audit_dir.path().join("audit.db"),
            AuditKeys,
        )
        .unwrap();
        let mut command_context = oxideterm_audit::AuditContext::new(
            audit_service.client(),
            oxideterm_audit::AuditSource::Plugin,
        );
        command_context.agent_id = Some(oxideterm_audit::redact("plugin.test"));
        command_context.parent_id = Some("command-parent".into());
        let mut event_context = command_context.clone();
        event_context.parent_id = Some("event-parent".into());
        let runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("plugin entity test runtime"),
        );
        let workspace_owner = cx.new(|cx| {
            PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
        });
        // The page mount may disappear while the workspace-owned Entity remains
        // alive. This models the manager surface transitioning visible->hidden.
        let visible_manager_mount = workspace_owner.clone();
        let (confirm_response_tx, confirm_response_rx) = std::sync::mpsc::channel();
        let (import_response_tx, _import_response_rx) = std::sync::mpsc::channel();
        let (runtime_delivery_tx, request_senders, import_delivery_tx) =
            workspace_owner.update(cx, |entity, cx| {
                assert!(entity.start_runtime_services());
                entity.configure_subscription_samples(
                    vec![(
                        PluginSubscriptionSample::Profiler,
                        serde_json::json!({ "nodes": [] }),
                    )],
                    None,
                    cx,
                );
                entity.oxide_import_contexts.insert(
                    11,
                    PluginOxideImportContext {
                        plugin_id: Arc::from("plugin.test"),
                        progress_registration_id: None,
                        request_id: "import-hidden".to_string(),
                        options: NativePluginOxidePostImportOptions {
                            import_app_settings: false,
                            selected_app_settings_sections: None,
                            import_plugin_settings: false,
                            selected_plugin_ids: None,
                            import_quick_commands: false,
                            quick_command_strategy: oxideterm_plugin_host_api::sync::
                                NativePluginQuickCommandImportStrategy::Rename,
                        },
                        response_tx: import_response_tx,
                    },
                );
                (
                    entity.runtime_delivery_tx.clone(),
                    entity.runtime_request_senders(),
                    entity.oxide_import_delivery_tx.clone(),
                )
            });

        drop(visible_manager_mount);

        runtime_delivery_tx
            .send(NativePluginRuntimeDelivery::CommandDispatch {
                plugin_id: "plugin.test".to_string(),
                audit_context: Some(command_context),
                result: Ok(plugin_runtime::NativePluginRuntimeCommandDispatch {
                    plugin_id: "plugin.test".to_string(),
                    command: "demo.command".to_string(),
                    response: plugin_runtime::PluginResponse::ok(
                        "command-hidden",
                        serde_json::Value::Null,
                    ),
                    messages: Vec::new(),
                    effects: Vec::new(),
                }),
            })
            .expect("hidden command delivery");
        runtime_delivery_tx
            .send(NativePluginRuntimeDelivery::EventDispatch {
                plugin_id: "plugin.test".to_string(),
                audit_context: Some(event_context),
                result: Ok(plugin_runtime::NativePluginRuntimeEventDispatch {
                    plugin_id: "plugin.test".to_string(),
                    event: plugin_runtime::PluginEvent {
                        name: "demo.event".to_string(),
                        payload: serde_json::Value::Null,
                    },
                    response: plugin_runtime::PluginResponse::ok(
                        "event-hidden",
                        serde_json::Value::Null,
                    ),
                    messages: Vec::new(),
                    effects: Vec::new(),
                }),
            })
            .expect("hidden event delivery");
        request_senders
            .confirm
            .send(NativePluginConfirmRequest {
                plugin_id: "plugin.test".to_string(),
                request_id: "confirm-hidden".to_string(),
                title: "Confirm".to_string(),
                description: "Continue hidden request".to_string(),
                response_tx: confirm_response_tx,
            })
            .expect("hidden confirm delivery");
        import_delivery_tx
            .send(NativePluginOxideImportWorkerMessage::Done {
                operation_id: 11,
                result: Err(()),
            })
            .expect("hidden import completion");

        cx.run_until_parked();

        workspace_owner.update(cx, |entity, cx| {
            let mut runtime_intents = entity.take_runtime_intents();
            assert!(matches!(runtime_intents.pop_front(), Some(PluginRuntimeIntent::ApplyEffects {
                audit_context: Some(context),
                refresh: PluginRuntimeAdapterRefresh::TerminalHooks,
                ..
            }) if context.parent_id.as_deref() == Some("command-parent") && context.agent_id.as_deref().map(String::as_str) == Some("plugin.test")));
            assert!(matches!(runtime_intents.pop_front(), Some(PluginRuntimeIntent::ApplyEffects {
                audit_context: Some(context),
                refresh: PluginRuntimeAdapterRefresh::TerminalInputInterceptors,
                ..
            }) if context.parent_id.as_deref() == Some("event-parent") && context.agent_id.as_deref().map(String::as_str) == Some("plugin.test")));
            assert!(runtime_intents.is_empty());

            assert!(entity.promote_confirm_request());
            let confirm_generation = entity
                .begin_confirm_exit(true)
                .expect("hidden confirm generation");
            assert!(!entity.finish_confirm_exit(confirm_generation));

            assert!(matches!(
                entity.take_oxide_import_intents().pop_front(),
                Some(PluginOxideImportIntent::Complete { request_id, .. })
                    if request_id == "import-hidden"
            ));

            // Profiler sampling here belongs to a plugin runtime subscription,
            // not to the hidden manager page, so it must remain active.
            assert!(entity.subscription_sampler_running);
            assert_eq!(
                entity.subscription_samples(),
                vec![PluginSubscriptionSample::Profiler]
            );
            assert!(entity.runtime_profiler_metrics_due(Duration::from_secs(1)));
            entity.configure_subscription_samples(Vec::new(), None, cx);
        });
        assert_eq!(confirm_response_rx.try_recv(), Ok(true));
    }

    fn assert_workspace_released_response(response: plugin_runtime::PluginResponse) {
        assert!(matches!(
            response.result,
            plugin_runtime::PluginResponseResult::Error { error }
                if error.code == NATIVE_PLUGIN_WORKSPACE_RELEASED_CODE
        ));
    }

    #[gpui::test]
    fn release_shutdown_is_idempotent_and_aborts_runtime_producers(cx: &mut TestAppContext) {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("plugin entity test runtime"),
        );
        let entity = cx.new(|cx| {
            PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
        });
        let shutdown_invocations = Arc::new(AtomicUsize::new(0));
        let shutdown_targets = Arc::new(AtomicUsize::new(0));
        entity.update(cx, |entity, cx| {
            entity.release_shutdown_invocations = Some(Arc::clone(&shutdown_invocations));
            entity.release_shutdown_targets = Some(Arc::clone(&shutdown_targets));
            entity
                .active_runtime_plugin_ids
                .insert("plugin.release".to_string());
            entity.manager_operation_in_flight = true;
            entity.configure_subscription_samples(
                vec![(
                    PluginSubscriptionSample::Layout,
                    serde_json::json!({"activeTabId": "tab-release"}),
                )],
                None,
                cx,
            );
            assert!(entity.subscription_sampler_running);
            assert!(entity.subscription_sampler_task.is_some());
            entity.spawn_owned_task(std::future::pending::<()>());
            assert_eq!(
                entity
                    .owned_tasks
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .len(),
                2
            );
            assert!(entity.begin_release_shutdown());
            assert!(!entity.begin_release_shutdown());
            assert!(
                entity
                    .owned_tasks
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .is_empty()
            );
            assert!(!entity.subscription_sampler_running);
            assert!(entity.subscription_sampler_task.is_none());
            assert!(entity.subscription_samples.is_empty());
            assert!(!entity.manager_operation_in_flight);
            assert!(!entity.start_runtime_services());
            entity.configure_subscription_samples(
                vec![(PluginSubscriptionSample::Layout, serde_json::json!({}))],
                None,
                cx,
            );
            assert!(!entity.subscription_sampler_running);
        });

        assert_eq!(shutdown_invocations.load(Ordering::SeqCst), 1);
        assert_eq!(shutdown_targets.load(Ordering::SeqCst), 1);
    }

    #[gpui::test]
    fn last_entity_owner_release_rejects_pending_requests_and_stops_waiters(
        cx: &mut TestAppContext,
    ) {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("plugin entity test runtime"),
        );
        let entity = cx.new(|cx| {
            PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
        });
        let shutdown_invocations = Arc::new(AtomicUsize::new(0));
        let shutdown_targets = Arc::new(AtomicUsize::new(0));
        let senders = entity.read_with(cx, |entity, _cx| entity.runtime_request_senders());
        let (active_confirm_tx, active_confirm_rx) = std::sync::mpsc::channel();
        let (queued_confirm_tx, queued_confirm_rx) = std::sync::mpsc::channel();
        let (terminal_response_tx, terminal_response_rx) = std::sync::mpsc::channel();
        let (sync_response_tx, sync_response_rx) = std::sync::mpsc::channel();
        senders
            .confirm
            .send(NativePluginConfirmRequest {
                plugin_id: "plugin.release".to_string(),
                request_id: "confirm-active".to_string(),
                title: "Active".to_string(),
                description: "Already answered before release".to_string(),
                response_tx: active_confirm_tx,
            })
            .expect("active confirm request");
        senders
            .confirm
            .send(NativePluginConfirmRequest {
                plugin_id: "plugin.release".to_string(),
                request_id: "confirm-queued".to_string(),
                title: "Queued".to_string(),
                description: "Rejected on release".to_string(),
                response_tx: queued_confirm_tx,
            })
            .expect("queued confirm request");
        senders
            .terminal
            .send(NativePluginTerminalRequest {
                plugin_id: "plugin.release".to_string(),
                request_id: "terminal-release".to_string(),
                action: NativePluginTerminalAction::ClearBuffer {
                    node_id: "node-release".to_string(),
                },
                response_tx: terminal_response_tx,
            })
            .expect("terminal request");
        senders
            .sync
            .send(NativePluginSyncRequest {
                request_id: "sync-release".to_string(),
                action: NativePluginSyncAction::ReportProgress {
                    plugin_id: "plugin.release".to_string(),
                    registration_id: "progress-release".to_string(),
                    value: serde_json::json!({"current": 1}),
                },
                response_tx: sync_response_tx,
            })
            .expect("sync request");

        entity.update(cx, |entity, _cx| {
            entity.release_shutdown_invocations = Some(Arc::clone(&shutdown_invocations));
            entity.release_shutdown_targets = Some(Arc::clone(&shutdown_targets));
            entity
                .active_runtime_plugin_ids
                .insert("plugin.release".to_string());
            assert!(entity.promote_confirm_request());
            assert!(entity.begin_confirm_exit(true).is_some());
        });
        let (manager_wake, runtime_delivery_wake, runtime_request_wake, oxide_import_wake) = cx
            .read(|cx| {
                let entity = entity.read(cx);
                (
                    entity.manager_delivery_tx.wake(),
                    entity.runtime_delivery_tx.wake(),
                    entity.runtime_request_wake.clone(),
                    entity.oxide_import_delivery_tx.wake(),
                )
            });

        let retained_for_detached_window = entity.clone();
        drop(entity);
        cx.update(|_cx| {});
        cx.run_until_parked();

        // Closing one window cannot stop plugins while a detached owner retains the Entity.
        assert_eq!(shutdown_invocations.load(Ordering::SeqCst), 0);
        assert!(!manager_wake.is_stopped());
        assert_eq!(active_confirm_rx.try_recv(), Ok(true));
        assert!(queued_confirm_rx.try_recv().is_err());
        assert!(terminal_response_rx.try_recv().is_err());
        assert!(sync_response_rx.try_recv().is_err());

        drop(retained_for_detached_window);
        cx.update(|_cx| {});
        cx.run_until_parked();

        // Releasing the final shared owner ends delivery and rejects every pending action.
        assert!(manager_wake.is_stopped());
        assert!(runtime_delivery_wake.is_stopped());
        assert!(runtime_request_wake.is_stopped());
        assert!(oxide_import_wake.is_stopped());
        assert_eq!(shutdown_invocations.load(Ordering::SeqCst), 1);
        assert_eq!(shutdown_targets.load(Ordering::SeqCst), 1);
        assert_eq!(queued_confirm_rx.try_recv(), Ok(false));
        assert_workspace_released_response(
            terminal_response_rx
                .try_recv()
                .expect("terminal release response"),
        );
        assert_workspace_released_response(
            sync_response_rx.try_recv().expect("sync release response"),
        );
        assert!(matches!(
            active_confirm_rx.try_recv(),
            Err(std::sync::mpsc::TryRecvError::Disconnected)
        ));
    }

    #[gpui::test]
    fn subscription_sampling_state_and_lifecycle_are_entity_owned(cx: &mut TestAppContext) {
        let runtime = Arc::new(
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("plugin entity test runtime"),
        );
        let entity = cx.new(|cx| {
            PluginWorkspaceEntity::new(runtime, plugin_host::NativePluginRegistry::default(), cx)
        });
        let initial_layout = serde_json::json!({"tabCount": 1});
        entity.update(cx, |entity, cx| {
            assert!(entity.start_runtime_services());
            assert!(!entity.start_runtime_services());
            entity.configure_subscription_samples(
                vec![(PluginSubscriptionSample::Layout, initial_layout.clone())],
                Some(7),
                cx,
            );
            assert!(entity.subscription_sampler_running);
            assert_eq!(
                entity.subscription_samples(),
                vec![PluginSubscriptionSample::Layout]
            );

            let (previous, unchanged) = entity.update_subscription_snapshot(
                PluginSubscriptionSample::Layout,
                initial_layout.clone(),
            );
            assert!(previous.is_none());
            assert_eq!(unchanged, initial_layout);

            let next_layout = serde_json::json!({"tabCount": 2});
            let (previous, current) = entity.update_subscription_snapshot(
                PluginSubscriptionSample::Layout,
                next_layout.clone(),
            );
            assert_eq!(previous, Some(serde_json::json!({"tabCount": 1})));
            assert_eq!(current, next_layout);

            assert!(entity.transfer_progress_due(Duration::from_secs(1)));
            assert!(!entity.transfer_progress_due(Duration::from_secs(1)));
            assert!(entity.runtime_profiler_metrics_due(Duration::from_secs(1)));
            assert!(!entity.runtime_profiler_metrics_due(Duration::from_secs(1)));
            assert_eq!(entity.advance_event_log_last_id(9), 7);

            entity.configure_subscription_samples(Vec::new(), None, cx);
            assert!(!entity.subscription_sampler_running);
            assert!(entity.subscription_samples().is_empty());
        });
    }
}
