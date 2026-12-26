// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{delivery, plugin_host, plugin_manager, plugin_runtime, plugin_ui};
use gpui::AppContext;
use gpui::Context;
use oxideterm_gpui_terminal::SharedTerminalSession;
use oxideterm_i18n::I18n;
use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::Arc,
};
mod activation;
mod delivery_loop;
pub mod discovery;
mod install;
mod subscriptions;
#[cfg(test)]
mod tests;
pub mod toolbar;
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

use oxideterm_plugin_host_api::bridge::requests::{
    NativePluginConfirmDialog, NativePluginConfirmRequest, NativePluginOxideImportCoreResult,
    NativePluginOxideImportWorkerMessage, NativePluginOxidePostImportOptions,
    NativePluginProductUiEffect, NativePluginRuntimeDelivery, NativePluginSyncRequest,
    NativePluginTerminalRequest,
};
#[cfg(test)]
use oxideterm_plugin_host_api::bridge::requests::{
    NativePluginSyncAction, NativePluginTerminalAction,
};

// Plugin-owned workers use bounded waits without involving the workspace heartbeat.
pub const NATIVE_PLUGIN_LIFECYCLE_TIMEOUT: Duration = Duration::from_secs(5);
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

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum PluginWorkspaceEvent {
    ManagerDeliveryReady,
    RuntimeRequestsReady,
    RuntimeSubscriptionSampleDue,
    RuntimeIntentsReady,
    OxideImportIntentsReady,
}
use oxideterm_plugin_host_api::bridge::requests::PluginRuntimeRequestSenders;
pub use oxideterm_plugin_host_api::bridge::subscriptions::PluginSubscriptionSample;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PluginRuntimeAdapterRefresh {
    None,
    TerminalHooks,
    TerminalInputInterceptors,
    All,
}

pub enum PluginRuntimeIntent {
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

pub enum PluginOxideImportIntent {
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

pub const NATIVE_PLUGIN_RUNTIME_FAILURE_DIAGNOSTIC: &str = "native_plugin_runtime_failure";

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
pub struct PluginWorkspaceEntity {
    pub activity_cache:
        std::cell::RefCell<oxideterm_plugin_host_api::bridge::snapshots::workspace::ActivityCache>,
    discovery_instances: discovery::DiscoveryInstances,
    discovery_lifetimes: HashMap<String, tokio_util::sync::CancellationToken>,
    discovery_catalog_changed: bool,
    pub connections: super::plugin_connections::PluginConnections,
    task_runtime: Arc<tokio::runtime::Runtime>,
    registry: Arc<plugin_host::NativePluginRegistry>,
    security_key_provider: Option<Arc<oxideterm_ssh::SecurityKeyProvider>>,
    security_key_registry: std::sync::Weak<plugin_host::NativePluginRegistry>,
    #[cfg(windows)]
    x11_runtime: oxideterm_ssh::WindowsX11Runtime,
    #[cfg(windows)]
    x11_reapers: Vec<std::thread::JoinHandle<()>>,
    runtime_hosts: plugin_runtime::NativePluginRuntimeHosts,
    wasm_queues: HashMap<String, activation::WasmQueue>,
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
    toolbar: toolbar::Toolbar,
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
    pending_samples: std::cell::Cell<u16>,
    sample_timers: HashMap<PluginSubscriptionSample, Task<()>>,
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
    pub fn new(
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
            activity_cache: Default::default(),
            discovery_instances: Default::default(),
            discovery_lifetimes: HashMap::new(),
            discovery_catalog_changed: false,
            connections: Default::default(),
            task_runtime,
            registry: Arc::new(registry),
            security_key_provider: None,
            security_key_registry: std::sync::Weak::new(),
            #[cfg(windows)]
            x11_runtime: Default::default(),
            #[cfg(windows)]
            x11_reapers: Vec::new(),
            runtime_hosts: Default::default(),
            wasm_queues: Default::default(),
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
            toolbar: toolbar::Toolbar::default(),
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
            pending_samples: std::cell::Cell::new(0),
            sample_timers: HashMap::new(),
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

    pub fn workbench(
        &mut self,
        context: plugin_ui::NativePluginUiControlContext,
        control: &plugin_host::NativePluginDeclarativeUiControl,
        generation: u64,
        tokens: oxideterm_theme::ThemeTokens,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> Option<gpui::Entity<plugin_ui::PluginTextWorkbench>> {
        let plugin = self
            .registry()
            .plugins()
            .iter()
            .find(|p| p.manifest.id == context.plugin_id)?;
        if !matches!(
            plugin.runtime_plan,
            plugin_host::NativePluginRuntimePlan::Wasm { .. }
        ) {
            return None;
        }
        let plugin = plugin.clone();
        let key = self.ui_state.sync_control(context, control, generation);
        if let Some(view) = self.ui_state.workbench(key) {
            view.update(cx, |view, cx| {
                view.update_definition(plugin, control.clone(), tokens, i18n.clone(), cx)
            });
            return Some(view);
        }
        let view = cx.new(|cx| {
            plugin_ui::PluginTextWorkbench::new(
                plugin,
                control.clone(),
                self.task_runtime.clone(),
                tokens,
                i18n.clone(),
                cx,
            )
        });
        self.ui_state.retain_workbench(key, view.clone());
        Some(view)
    }

    pub fn manager_operation_in_flight(&self) -> bool {
        self.manager_operation_in_flight
            || self.manager_state.active_install.is_some()
            || !self.remote_desktop_removals.is_empty()
    }

    pub fn take_next_package_install(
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

    pub fn plugin_change_in_flight(&self, id: &str) -> bool {
        self.manager_state.install_pending(Some(id))
            || self
                .manager_state
                .active_install
                .as_ref()
                .is_some_and(|active| active.expected_id.is_none())
            || !self.remote_desktop_removals.is_empty()
    }

    pub(super) fn mark_package_install(&mut self, expected_id: Option<&str>) {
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

    pub fn manager_state(&self) -> &plugin_manager::NativePluginManagerState {
        &self.manager_state
    }

    pub fn manager_state_mut(&mut self) -> &mut plugin_manager::NativePluginManagerState {
        &mut self.manager_state
    }

    pub fn ui_state(&self) -> &plugin_ui::NativePluginUiState {
        &self.ui_state
    }

    pub fn ui_state_mut(&mut self) -> &mut plugin_ui::NativePluginUiState {
        &mut self.ui_state
    }

    pub fn select_sidebar_panel(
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

    pub fn registry(&self) -> &plugin_host::NativePluginRegistry {
        &self.registry
    }

    pub fn registry_mut(&mut self) -> &mut plugin_host::NativePluginRegistry {
        Arc::make_mut(&mut self.registry)
    }

    pub fn registry_snapshot(&self) -> Arc<plugin_host::NativePluginRegistry> {
        Arc::clone(&self.registry)
    }

    pub fn acp_agents(&self) -> Vec<plugin_host::NativePluginAcpAgent> {
        if self.compatibility_refresh_pending || self.release_shutdown_started {
            Vec::new()
        } else {
            self.registry.acp_agents()
        }
    }

    pub fn mosh_executable(&self) -> Option<PathBuf> {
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

    pub fn et_executable(&self) -> Option<PathBuf> {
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

    pub fn x11_vcxsrv_available(&self) -> bool {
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
    pub fn bind_x11_runtime(&mut self, runtime: oxideterm_ssh::WindowsX11Runtime) {
        self.x11_runtime = runtime;
        self.sync_x11_runtime();
    }

    #[cfg(windows)]
    pub(super) fn sync_x11_runtime(&mut self) {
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
    pub(super) fn retire_x11_for_change(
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

    pub fn security_key_provider(&mut self) -> Option<Arc<oxideterm_ssh::SecurityKeyProvider>> {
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
        // Arc::make_mut also invalidates weak references on in-place registry edits.
        if let Some(provider) = &self.security_key_provider
            && self
                .security_key_registry
                .ptr_eq(&Arc::downgrade(&self.registry))
        {
            return Some(Arc::clone(provider));
        }
        let paths = self.registry.security_key_paths();
        if self.security_key_provider.as_ref().is_some_and(|provider| {
            !paths.as_ref().is_some_and(|(source, executable)| {
                provider.source() == Some(source.as_path()) && provider.executable() == executable
            })
        }) {
            self.retire_security_key(None);
        }
        let (source, executable) = paths?;
        self.security_key_registry = Arc::downgrade(&self.registry);
        let provider = self.security_key_provider.get_or_insert_with(|| {
            oxideterm_ssh::SecurityKeyProvider::from_plugin(source, executable)
        });
        Some(Arc::clone(provider))
    }

    pub fn retire_security_key(
        &mut self,
        plugin_id: Option<&str>,
    ) -> Option<std::thread::JoinHandle<()>> {
        if plugin_id.is_some_and(|id| id != oxideterm_ssh::SECURITY_KEY_PLUGIN_ID) {
            return None;
        }
        self.security_key_provider
            .take()
            .and_then(|provider| provider.retire())
    }

    pub fn remote_desktop_providers(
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
    pub fn remote_desktop_plugin_enabled(
        &self,
        protocol: oxideterm_remote_desktop::RemoteDesktopProtocol,
    ) -> bool {
        self.remote_desktop_plugin_capabilities(protocol).is_some()
    }

    pub fn installed_remote_desktop_plugin_id(
        &self,
        protocol: oxideterm_remote_desktop::RemoteDesktopProtocol,
    ) -> Option<&str> {
        self.registry
            .installed_remote_desktop_plugin(protocol)
            .map(|plugin| plugin.manifest.id.as_str())
    }

    pub fn remote_desktop_plugin_status(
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

    pub fn remote_desktop_plugin_capabilities(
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

    pub fn replace_registry(
        &mut self,
        mut registry: plugin_host::NativePluginRegistry,
        cx: &mut Context<Self>,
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
        self.registry = Arc::new(registry);
        self.reconcile_registry(cx);
    }

    fn reconcile_registry(&mut self, cx: &mut Context<Self>) {
        let enabled_runtime_plugin_ids = self
            .registry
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
            .chain(
                self.wasm_queues
                    .keys()
                    .filter(|id| !self.active_runtime_plugin_ids.contains(*id)),
            )
            .filter(|plugin_id| !enabled_runtime_plugin_ids.contains(plugin_id.as_str()))
            .cloned()
            .collect::<Vec<_>>();
        self.invalidate_toolbar(cx);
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

    pub fn set_plugin_enabled(
        &mut self,
        plugin_id: &str,
        enabled: bool,
        cx: &mut Context<Self>,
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
            self.invalidate_toolbar(cx);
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

    pub fn begin_remote_desktop_removal(&mut self, plugin_id: &str) {
        self.remote_desktop_removals.insert(plugin_id.to_string());
    }

    pub fn start_plugin_uninstall(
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

    pub fn uninstall_plugin(
        &mut self,
        plugin_id: &str,
        remove_storage: bool,
        cx: &mut Context<Self>,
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
            self.invalidate_toolbar(cx);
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

    pub(super) fn sync_remote_agent_plugins(&self) {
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

    pub(super) fn sync_language_plugins(&self, cx: &mut gpui::App) {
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
}
impl gpui::EventEmitter<PluginWorkspaceEvent> for PluginWorkspaceEntity {}
