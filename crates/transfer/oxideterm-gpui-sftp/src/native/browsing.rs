// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_environment::{CurrentDirectorySnapshot, CurrentDirectorySource};
use oxideterm_ssh::SshConnectionRegistry;

/// Borrow live endpoint maps only while resolving a request. Workers retain their own leases.
pub struct BrowserRoutes<'a> {
    pub ftp_sessions: &'a HashMap<String, Arc<oxideterm_sftp::FtpRuntime>>,
    pub container_file_sessions: &'a HashMap<String, Arc<oxideterm_sftp::ContainerRuntime>>,
    pub standalone_sftp_sessions: &'a HashMap<String, StandaloneSftpRuntime>,
    pub ssh_registry: &'a SshConnectionRegistry,
    pub node_router: &'a NodeRouter,
    pub dedicated_sftp_connections: &'a parking_lot::Mutex<HashMap<NodeId, DedicatedSftpRouteSlot>>,
    pub ssh_consumer_prompt_handler: &'a Arc<dyn SshPromptHandler>,
    pub ssh_consumer_managed_key_resolver: &'a ManagedKeyResolver,
    pub policy: &'a dyn BrowserPolicy,
}

pub trait BrowserPolicy {
    fn channel_strategy(&self, node_id: &NodeId) -> SshChannelStrategy;
    fn allows_sftp(&self, node_id: &NodeId) -> bool;
}
impl BrowserRoutes<'_> {
    fn dedicated_sftp_connection_slot(
        &self,
        node_id: &NodeId,
        route: Option<&ConnectionConsumerLease>,
    ) -> Arc<DedicatedSftpConnectionSlot> {
        let Some(route) = route else {
            return Arc::default();
        };
        let mut slots = self.dedicated_sftp_connections.lock();
        if let Some(previous) = slots.get(node_id)
            && previous.connection_id == route.connection_id()
            && let Some(slot) = previous.slot.upgrade()
        {
            return slot;
        }
        // A replacement route can use another jump transport while old requests drain.
        let slot = Arc::default();
        slots.insert(
            node_id.clone(),
            DedicatedSftpRouteSlot {
                connection_id: route.connection_id().to_owned(),
                slot: Arc::downgrade(&slot),
            },
        );
        slot
    }

    fn lease_sftp_route(&self, node_id: &NodeId) -> Option<Arc<ConnectionConsumerLease>> {
        let id = self.node_router.connection_id_for_node(node_id)?;
        if self
            .policy
            .channel_strategy(node_id)
            .requires_dedicated_consumers()
        {
            // The browsing transport owns the SFTP consumer; this lease only keeps its route alive.
            return self.node_router.lease_connection_handoff(&id).map(Arc::new);
        }
        self.ssh_registry
            .lease_consumer(
                &id,
                ConnectionConsumer::Sftp(uuid::Uuid::new_v4().to_string()),
            )
            .map(Arc::new)
    }

    pub fn surface_binding(
        &self,
        current: Option<&SftpSurfaceLease>,
        node_id: &NodeId,
    ) -> SurfaceBinding {
        if !self.policy.allows_sftp(node_id) {
            return SurfaceBinding::Clear;
        }
        if current.is_some_and(|lease| {
            &lease.node_id == node_id
                && self.node_router.connection_id_for_node(node_id).as_deref()
                    == Some(lease.route.connection_id())
        }) {
            return SurfaceBinding::Keep;
        }
        if let Some(route) = self.lease_sftp_route(node_id) {
            let lease = SftpSurfaceLease {
                node_id: node_id.clone(),
                _dedicated_slot: self.dedicated_sftp_connection_slot(node_id, Some(&route)),
                route,
            };
            SurfaceBinding::Replace(lease)
        } else {
            SurfaceBinding::Clear
        }
    }

    pub fn sftp_remote_backend(&self, remote_id: &SftpRemoteId) -> Option<SftpRemoteBackend> {
        match remote_id {
            SftpRemoteId::Ftp(id) => self
                .ftp_sessions
                .get(id)
                .cloned()
                .map(|runtime| SftpRemoteBackend::Ftp { runtime }),
            SftpRemoteId::Container(id) => self
                .container_file_sessions
                .get(id)
                .cloned()
                .map(|runtime| SftpRemoteBackend::Container { runtime }),
            SftpRemoteId::Node(node_id) => {
                if !self.policy.allows_sftp(node_id) {
                    return None;
                }
                let route = self.lease_sftp_route(node_id);
                Some(SftpRemoteBackend::Node {
                    router: self.node_router.clone(),
                    node_id: node_id.clone(),
                    channel_strategy: self.policy.channel_strategy(node_id),
                    prompt_handler: self.ssh_consumer_prompt_handler.clone(),
                    managed_key_resolver: self.ssh_consumer_managed_key_resolver.clone(),
                    dedicated_slot: self.dedicated_sftp_connection_slot(node_id, route.as_deref()),
                    _route_lease: route,
                })
            }
            SftpRemoteId::Standalone(profile_id) => self
                .standalone_sftp_sessions
                .get(profile_id)
                .map(|runtime| SftpRemoteBackend::Standalone {
                    handle: runtime.handle.clone(),
                }),
        }
    }

    pub fn acquire_sftp_transfer_backend(
        &self,
        remote_id: &SftpRemoteId,
        transfer_id: &str,
    ) -> Option<(SftpRemoteBackend, Option<ConnectionConsumerLease>)> {
        match remote_id {
            SftpRemoteId::Ftp(id) => self
                .ftp_sessions
                .get(id)
                .cloned()
                .map(|runtime| (SftpRemoteBackend::Ftp { runtime }, None)),
            SftpRemoteId::Container(id) => self
                .container_file_sessions
                .get(id)
                .cloned()
                .map(|runtime| (SftpRemoteBackend::Container { runtime }, None)),
            SftpRemoteId::Node(_) => Some((self.sftp_remote_backend(remote_id)?, None)),
            SftpRemoteId::Standalone(profile_id) => {
                let runtime = self.standalone_sftp_sessions.get(profile_id)?;
                let consumer = ConnectionConsumer::Sftp(format!(
                    "standalone-transfer:{profile_id}:{transfer_id}:{}",
                    uuid::Uuid::new_v4()
                ));
                let lease = self
                    .ssh_registry
                    .lease_consumer(&runtime.connection_id, consumer)?;
                Some((
                    SftpRemoteBackend::Standalone {
                        handle: lease.handle().clone(),
                    },
                    Some(lease),
                ))
            }
        }
    }

    pub fn sftp_remote_id_for_tab(
        &self,
        tab_id: TabId,
        sftp_tab_nodes: &HashMap<TabId, NodeId>,
        standalone_sftp_tabs: &HashMap<TabId, StandaloneSftpTabBinding>,
    ) -> Option<SftpRemoteId> {
        sftp_tab_nodes
            .get(&tab_id)
            .cloned()
            .map(SftpRemoteId::Node)
            .or_else(|| {
                standalone_sftp_tabs.get(&tab_id).map(|binding| {
                    if self.ftp_sessions.contains_key(&binding.primary_endpoint_id) {
                        return SftpRemoteId::Ftp(binding.primary_endpoint_id.clone());
                    }
                    if self
                        .container_file_sessions
                        .contains_key(&binding.primary_endpoint_id)
                    {
                        return SftpRemoteId::Container(binding.primary_endpoint_id.clone());
                    }
                    SftpRemoteId::Standalone(
                        binding
                            .secondary_endpoint_id
                            .as_ref()
                            .unwrap_or(&binding.primary_endpoint_id)
                            .clone(),
                    )
                })
            })
    }

    pub fn browser_titles(
        &self,
        remote_id: &SftpRemoteId,
        pair: Option<SftpRemoteId>,
        connection_store: &ConnectionStore,
        privacy_mode: bool,
        node_title: impl Fn(&NodeId) -> Option<String>,
    ) -> (String, Option<String>) {
        let remote_title = {
            let raw = match remote_id {
                SftpRemoteId::Ftp(id) => connection_store
                    .get_ftp_profile(id)
                    .map(|p| p.name.clone())
                    .or_else(|| {
                        self.ftp_sessions.get(id).map(|r| {
                            format!(
                                "{}@{}:{}",
                                r.options.username, r.options.host, r.options.port
                            )
                        })
                    })
                    .unwrap_or_else(|| id.clone()),
                SftpRemoteId::Container(id) => self
                    .container_file_sessions
                    .get(id)
                    .map(|r| r.config.label.clone())
                    .unwrap_or_else(|| id.clone()),
                SftpRemoteId::Node(node_id) => {
                    node_title(node_id).unwrap_or_else(|| node_id.0.clone())
                }
                SftpRemoteId::Standalone(endpoint_id) => self
                    .standalone_sftp_sessions
                    .get(endpoint_id)
                    .map(|runtime| runtime.title.clone())
                    .unwrap_or_else(|| endpoint_id.clone()),
            };
            if privacy_mode {
                oxideterm_gpui_ui::mask_display_name(&raw, None)
            } else {
                raw
            }
        };
        let pair_primary_title = pair.map(|remote_id| match remote_id {
            SftpRemoteId::Ftp(id) => id,
            SftpRemoteId::Container(id) => self
                .container_file_sessions
                .get(&id)
                .map(|r| r.config.label.clone())
                .unwrap_or(id),
            SftpRemoteId::Node(node_id) => node_id.0,
            SftpRemoteId::Standalone(endpoint_id) => connection_store
                .get_standalone_sftp_profile(&endpoint_id)
                .map(|profile| profile.host.clone())
                .unwrap_or(endpoint_id),
        });
        let remote_title = match remote_id {
            SftpRemoteId::Standalone(endpoint_id) if endpoint_id.ends_with(":secondary") => {
                let profile_id = endpoint_id.trim_end_matches(":secondary");
                connection_store
                    .get_standalone_sftp_profile(profile_id)
                    .and_then(|profile| profile.secondary_endpoint.as_ref())
                    .map(|endpoint| endpoint.host.clone())
                    .unwrap_or(remote_title)
            }
            _ => remote_title,
        };
        (remote_title, pair_primary_title)
    }
}
pub enum SurfaceBinding {
    Keep,
    Clear,
    Replace(SftpSurfaceLease),
}
pub enum BrowserEffect {
    Bind(NodeId, String, String),
    Toast(String, Option<String>, TerminalNoticeVariant),
    Reconnect(NodeId, String, u64, bool),
    Notice(TerminalNotice),
    ReloadPair,
}

impl SftpWorkers<'_> {
    pub fn start_pending(
        &self,
        view: &Entity<SftpWorkspaceEntity>,
        visible: impl FnOnce(SftpSurfaceId, &SftpRemoteId, &App) -> bool,
        cx: &mut App,
    ) -> bool {
        let (surface_id, remote_id) = {
            let sftp = view.read(cx);
            let Some(surface_id) = sftp.current_surface_id else {
                return false;
            };
            let Some(remote_id) = sftp.current_remote_id.clone() else {
                return false;
            };
            (surface_id, remote_id)
        };
        if !visible(surface_id, &remote_id, cx) {
            return false;
        }
        let Some(request) = view.update(cx, |state, _| {
            state.start_remote_load(surface_id, &remote_id)
        }) else {
            return false;
        };
        self.spawn_sftp_remote_load(request, view.read(cx).worker_sender());
        true
    }

    pub fn load_primary(&self, view: &Entity<SftpWorkspaceEntity>, cx: &mut App) {
        let Some((surface_id, remote_id, path, view_generation, delivery)) = ({
            let sftp = view.read(cx);
            match (sftp.current_surface_id, sftp.pair_primary_remote_id.clone()) {
                (Some(surface_id), Some(remote_id)) => Some((
                    surface_id,
                    remote_id,
                    sftp.local_path.clone(),
                    sftp.view_generation,
                    sftp.worker_sender(),
                )),
                _ => None,
            }
        }) else {
            return;
        };
        let backend = self.pane_backend(SftpPane::Local, &remote_id);
        let ticket = view.update(cx, |sftp, cx| {
            sftp.pair_primary_loading = true;
            let ticket = sftp.begin_browse(SftpPane::Local);
            cx.notify();
            ticket
        });
        self.runtime.spawn(async move {
            let result = if let Some(backend) = backend {
                ticket
                    .run(
                        &delivery,
                        files::load_remote_sftp_listing_inner(
                            backend,
                            &path,
                            true,
                            Some((&ticket, &delivery)),
                        ),
                    )
                    .await
            } else {
                Err("SFTP endpoint is no longer available".to_string())
            };
            ticket.finish(
                &delivery,
                SftpWorkerResult::PairPrimaryList {
                    surface_id,
                    remote_id,
                    view_generation,
                    path,
                    result,
                },
            );
        });
    }

    pub fn complete_path(
        &self,
        view: &Entity<SftpWorkspaceEntity>,
        input: SftpInput,
        cx: &mut App,
    ) {
        let Some(SftpCompletionLoad {
            pane,
            generation,
            remote_id,
            parent_path,
        }) = view.update(cx, |state, cx| state.refresh_path_completion(input, cx))
        else {
            return;
        };
        let Some(backend) = self.pane_backend(pane, &remote_id) else {
            return;
        };
        let tx = view.read(cx).worker_sender();
        self.runtime.spawn(async move {
            let result = load_remote_sftp_completion_listing(backend, &parent_path)
                .await
                .map(|listing| {
                    Arc::unwrap_or_clone(listing.files)
                        .into_iter()
                        .map(sftp_path_completion_candidate)
                        .collect()
                });
            let _ = tx.send(match pane {
                SftpPane::Local => SftpWorkerResult::PairPrimaryPathCompletion {
                    generation,
                    remote_id,
                    parent_path,
                    result,
                },
                SftpPane::Remote => SftpWorkerResult::RemotePathCompletion {
                    generation,
                    remote_id,
                    parent_path,
                    result,
                },
            });
        });
    }

    pub fn spawn_sftp_elevation(
        &self,
        surface_id: SftpSurfaceId,
        pane: SftpPane,
        remote_id: SftpRemoteId,
        view_generation: u64,
        config: oxideterm_sftp::SftpElevationConfig,
        password: Option<zeroize::Zeroizing<String>>,
        tx: delivery::ActiveDeliverySender<SftpWorkerResult>,
    ) {
        let Some(backend) = self.routes.backend(&remote_id) else {
            let _ = tx.send(SftpWorkerResult::ElevationComplete {
                surface_id,
                pane,
                remote_id,
                view_generation,
                result: Err(oxideterm_sftp::SftpElevationError::Transport(
                    "SFTP endpoint is no longer available".into(),
                )),
            });
            return;
        };
        let route_lease = self.routes.lease_elevation_consumer(&remote_id);
        let runtime = self.runtime.clone();
        runtime.spawn(async move {
            let result = backend
                .open_elevated(remote_id.clone(), config, password, route_lease)
                .await;
            let _ = tx.send(SftpWorkerResult::ElevationComplete {
                surface_id,
                pane,
                remote_id,
                view_generation,
                result,
            });
        });
    }

    pub fn dispatch_browser(
        &self,
        effect: SftpWorkspaceEffect,
        delivery: &delivery::ActiveDeliverySender<SftpWorkerResult>,
        visible: impl FnOnce(SftpSurfaceId, &SftpRemoteId) -> bool,
    ) -> Option<BrowserEffect> {
        match effect {
            SftpWorkspaceEffect::BindSession {
                remote_id,
                session_id,
                cwd,
            } => {
                return Some(BrowserEffect::Bind(
                    remote_id.node_id()?.clone(),
                    session_id,
                    cwd,
                ));
            }
            SftpWorkspaceEffect::LoadBackgroundTransfers {
                remote_id,
                generation,
            } => {
                self.spawn_sftp_background_transfer_load_with_sender(
                    remote_id,
                    generation,
                    delivery.clone(),
                );
            }
            SftpWorkspaceEffect::LoadIncompleteTransfers {
                remote_id,
                generation,
            } => {
                self.spawn_sftp_incomplete_load_with_sender(
                    remote_id,
                    generation,
                    delivery.clone(),
                );
            }
            SftpWorkspaceEffect::RemoteLoadPending {
                surface_id,
                remote_id,
            } => {
                if visible(surface_id, &remote_id) {
                    let _ = delivery.send(SftpWorkerResult::StartRemoteLoad {
                        surface_id,
                        remote_id,
                    });
                }
            }
            SftpWorkspaceEffect::StartRemoteLoad(request) => {
                self.spawn_sftp_remote_load(request, delivery.clone());
            }
            SftpWorkspaceEffect::TreeChildrenLoadFailed { path, error } => {
                return Some(BrowserEffect::Toast(
                    self.i18n.t("sftp.toast.load_more_failed"),
                    Some(format!("{path}: {error}")),
                    TerminalNoticeVariant::Error,
                ));
            }
            SftpWorkspaceEffect::StartTreeChildrenLoad {
                surface_id,
                remote_id,
                view_generation,
                tree_generation,
                path,
            } => {
                self.spawn_sftp_tree_children_load(
                    surface_id,
                    remote_id,
                    view_generation,
                    tree_generation,
                    path,
                    delivery.clone(),
                );
            }
            SftpWorkspaceEffect::TransferFinishedForReconnect {
                id,
                remote_id,
                transfer_id,
                success,
            } => {
                return Some(BrowserEffect::Reconnect(
                    remote_id.node_id()?.clone(),
                    transfer_id,
                    id,
                    success,
                ));
            }
            SftpWorkspaceEffect::TransferBatchCompleted(batch) => {
                return batch.notice(self.i18n).map(BrowserEffect::Notice);
            }
            SftpWorkspaceEffect::StartTransfer(launch) => {
                self.spawn_sftp_transfer_launch_with_sender(launch, delivery.clone());
            }
            SftpWorkspaceEffect::Toast {
                title,
                description,
                variant,
            } => return Some(BrowserEffect::Toast(title, description, variant)),
            SftpWorkspaceEffect::ElevationEnabled {
                target_user,
                server_path,
            } => {
                return Some(BrowserEffect::Toast(
                    self.i18n
                        .t("sftp.elevation.toast_enabled")
                        .replace("{{user}}", &target_user),
                    Some(server_path),
                    TerminalNoticeVariant::Success,
                ));
            }
            SftpWorkspaceEffect::ElevationLost { target_user } => {
                return Some(BrowserEffect::Toast(
                    self.i18n
                        .t("sftp.elevation.toast_disconnected")
                        .replace("{{user}}", &target_user),
                    None,
                    TerminalNoticeVariant::Warning,
                ));
            }
            SftpWorkspaceEffect::ExternalEditNotice { file_name, outcome } => {
                let (title, description, variant) = match outcome {
                    SftpExternalEditNoticeKind::Synced => (
                        self.i18n.t("sftp.external_edit.toast_synced"),
                        Some(file_name),
                        TerminalNoticeVariant::Success,
                    ),
                    SftpExternalEditNoticeKind::Reloaded => (
                        self.i18n.t("sftp.external_edit.toast_reloaded"),
                        Some(file_name),
                        TerminalNoticeVariant::Default,
                    ),
                    SftpExternalEditNoticeKind::Conflict => (
                        self.i18n.t("sftp.external_edit.toast_conflict"),
                        Some(file_name),
                        TerminalNoticeVariant::Warning,
                    ),
                    SftpExternalEditNoticeKind::ElevationLost => (
                        self.i18n.t("sftp.external_edit.toast_elevation_lost"),
                        Some(file_name),
                        TerminalNoticeVariant::Warning,
                    ),
                    SftpExternalEditNoticeKind::SyncFailed(err) => (
                        self.i18n.t("sftp.external_edit.toast_sync_failed"),
                        Some(format!("{file_name}: {err}")),
                        TerminalNoticeVariant::Error,
                    ),
                    SftpExternalEditNoticeKind::LaunchFailed(err) => (
                        self.i18n.t("sftp.external_edit.toast_launch_failed"),
                        Some(format!("{file_name}: {err}")),
                        TerminalNoticeVariant::Error,
                    ),
                };
                return Some(BrowserEffect::Toast(title, description, variant));
            }
            SftpWorkspaceEffect::ReloadPairPrimaryDirectory => {
                return Some(BrowserEffect::ReloadPair);
            }
        }
        None
    }
}
impl SftpWorkspaceEntity {
    pub fn follow_directory(
        &self,
        enabled: bool,
        node: &NodeId,
        target: Option<&NodeId>,
        trigger: Option<PaneId>,
        pane: impl FnOnce() -> Option<PaneId>,
        snapshot: impl FnOnce(CurrentDirectoryScope, PaneId) -> Option<CurrentDirectorySnapshot>,
    ) -> Option<String> {
        if target != Some(node) {
            return None;
        }
        let pane = pane()?;
        if trigger.is_some_and(|id| id != pane) {
            return None;
        }
        let snapshot = snapshot(CurrentDirectoryScope::ssh_node(node.0.clone()), pane)?;
        if snapshot.source() != CurrentDirectorySource::ShellIntegration {
            return None;
        }
        self.auto_follow_path(enabled, node, snapshot.path())
            .map(str::to_owned)
    }
    pub fn retire_sidebar(&mut self, target: Option<&NodeId>, cx: &mut Context<Self>) -> bool {
        if self.current_surface_id == Some(SftpSurfaceId::Sidebar)
            && let Some(previous) = self.current_remote_id.clone()
            && Some(&previous) != target.cloned().map(SftpRemoteId::Node).as_ref()
        {
            self.deactivate_view(SftpSurfaceId::Sidebar, &previous, cx);
            return true;
        }
        false
    }
    pub fn resume_sidebar(&mut self, node: NodeId, cx: &mut Context<Self>) {
        let remote = SftpRemoteId::Node(node);
        if self.current_surface_id != Some(SftpSurfaceId::Sidebar)
            || self.current_remote_id.as_ref() != Some(&remote)
        {
            self.activate_view(SftpSurfaceId::Sidebar, remote);
            cx.notify();
        }
    }
}

impl StandaloneSftpTabBinding {
    pub fn existing_tab(&self, tabs: &HashMap<TabId, Self>) -> Option<TabId> {
        tabs.iter().find_map(|(id, other)| {
            (self.primary_endpoint_id == other.primary_endpoint_id
                && self.secondary_endpoint_id.as_ref().is_none_or(|secondary| {
                    other.secondary_endpoint_id.as_ref() == Some(secondary)
                }))
            .then_some(*id)
        })
    }
}

impl BrowserRoutes<'_> {
    pub fn transfer_target(&self, key: &str) -> Option<SftpRemoteId> {
        if let Some(id) = key.strip_prefix("standalone-sftp:") {
            self.standalone_sftp_sessions
                .contains_key(id)
                .then(|| SftpRemoteId::Standalone(id.to_owned()))
        } else if let Some(id) = key.strip_prefix("ftp:") {
            self.ftp_sessions
                .contains_key(id)
                .then(|| SftpRemoteId::Ftp(id.to_owned()))
        } else if let Some(id) = key.strip_prefix("container:") {
            self.container_file_sessions
                .contains_key(id)
                .then(|| SftpRemoteId::Container(id.to_owned()))
        } else {
            Some(SftpRemoteId::Node(NodeId::new(key)))
        }
    }
    pub fn transfer_title(
        &self,
        remote_key: &str,
        node_title: impl FnOnce(&NodeId) -> Option<String>,
        i18n: &I18n,
    ) -> String {
        if let Some(endpoint_id) = remote_key.strip_prefix("standalone-sftp:") {
            self.standalone_sftp_sessions
                .get(endpoint_id)
                .map(|runtime| runtime.title.clone())
        } else if let Some(endpoint_id) = remote_key.strip_prefix("ftp:") {
            self.ftp_sessions
                .get(endpoint_id)
                .map(|runtime| runtime.options.host.clone())
        } else if let Some(endpoint_id) = remote_key.strip_prefix("container:") {
            self.container_file_sessions
                .get(endpoint_id)
                .map(|runtime| runtime.config.label.clone())
        } else {
            node_title(&NodeId::new(remote_key))
        }
        .unwrap_or_else(|| i18n.t("sidebar.panels.sftp"))
    }
    pub fn activate_standalone(
        &self,
        view: &Entity<SftpWorkspaceEntity>,
        tab: TabId,
        binding: StandaloneSftpTabBinding,
        initial_path: Option<String>,
        cx: &mut App,
    ) -> Option<String> {
        let surface = SftpSurfaceId::Tab(tab);
        let endpoint = binding.primary_endpoint_id;
        let path = if let Some(secondary) = binding.secondary_endpoint_id {
            view.update(cx, |state, cx| {
                state.activate_pair_view(
                    surface,
                    SftpRemoteId::Standalone(endpoint),
                    SftpRemoteId::Standalone(secondary),
                    initial_path,
                );
                cx.notify();
            });
            binding.secondary_initial_remote_path
        } else {
            let remote = if self.ftp_sessions.contains_key(&endpoint) {
                SftpRemoteId::Ftp(endpoint)
            } else if self.container_file_sessions.contains_key(&endpoint) {
                SftpRemoteId::Container(endpoint)
            } else {
                SftpRemoteId::Standalone(endpoint)
            };
            view.update(cx, |state, cx| {
                state.activate_view(surface, remote);
                cx.notify();
            });
            initial_path
        };
        path.filter(|path| !path.trim().is_empty())
    }
}

impl SftpWorkspaceEntity {
    pub fn bound_to_sidebar(&self, node: &NodeId) -> bool {
        self.current_surface_id == Some(SftpSurfaceId::Sidebar)
            && self
                .current_remote_id
                .as_ref()
                .and_then(SftpRemoteId::node_id)
                == Some(node)
    }
    pub fn update_ready_for(
        &mut self,
        node: &NodeId,
        ready: bool,
        cwd: &Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self
            .current_remote_id
            .as_ref()
            .and_then(SftpRemoteId::node_id)
            == Some(node)
        {
            self.apply_router_sftp_ready(ready, cwd.clone());
            cx.notify();
        }
    }
}
