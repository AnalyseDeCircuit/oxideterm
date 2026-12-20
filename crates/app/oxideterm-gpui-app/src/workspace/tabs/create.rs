use super::*;
use crate::workspace::new_connection::{
    EtConnectionOptions, MoshConnectionOptions, SshTerminalConnectionOptions,
};
use crate::workspace::root::init::terminal_preference_overrides;
use oxideterm_connections::{SavedUpstreamProxyPolicy, SshChannelStrategy};
use oxideterm_gpui_connections::EtJumphostConnectionOptions;
use oxideterm_remote_desktop::{
    RemoteDesktopConnectionProfile, RemoteDesktopEndpoint, RemoteDesktopProtocol,
    RemoteDesktopSecret,
};
use oxideterm_session_adapter::managed_key_resolver_from_store;
use oxideterm_session_adapter::upstream_proxy_config_from_saved_policy;
use oxideterm_ssh_launch::{RemoteDesktopLaunchProtocol, TemporaryRemoteDesktopLaunch};

const SSH_ROOT_NODE_ID_PREFIX: &str = "ssh";

fn next_available_ssh_root_node_id(
    next_sequence: &mut u64,
    mut node_exists: impl FnMut(&NodeId) -> bool,
) -> NodeId {
    loop {
        let sequence = *next_sequence;
        // Restored session trees can already own numeric ids while the workspace counter
        // starts from one, so allocation must skip every live logical node owner.
        *next_sequence = sequence.wrapping_add(1).max(1);
        let node_id = NodeId::new(format!("{SSH_ROOT_NODE_ID_PREFIX}-{sequence}"));
        if !node_exists(&node_id) {
            return node_id;
        }
    }
}

fn attach_saved_owner_to_reused_ssh_node(
    node: &mut WorkspaceSshNode,
    saved_connection_id: &str,
) -> bool {
    // Saved SSH credentials are node-owned. Attach an owner only when the user
    // reached this node through an explicit saved-connection action.
    let saved_connection_id = saved_connection_id.trim();
    if saved_connection_id.is_empty() || node.saved_connection_id.is_some() {
        return false;
    }
    node.saved_connection_id = Some(saved_connection_id.to_string());
    true
}

fn should_use_dedicated_terminal_connection(
    allow_dedicated_connection: bool,
    saved_policy: Option<bool>,
    manual_node_policy: bool,
    channel_strategy: SshChannelStrategy,
) -> bool {
    // Initial tabs and reconnect remounts must consume the node connection that
    // was just authenticated. Only explicit additional terminals may isolate.
    allow_dedicated_connection
        && (channel_strategy.requires_dedicated_consumers()
            || saved_policy.unwrap_or(manual_node_policy))
}

enum DuplicateTerminalTarget {
    Local {
        pane_id: PaneId,
        session_id: TerminalSessionId,
        group: Option<bool>,
    },
    Ssh {
        pane_id: PaneId,
        node_id: NodeId,
        group: Option<bool>,
    },
}

fn resolve_duplicated_local_cwd(
    is_wsl: bool,
    live_cwd: Option<(
        std::path::PathBuf,
        oxideterm_environment::CurrentDirectorySource,
    )>,
    fallback_cwd: Option<std::path::PathBuf>,
    mut is_existing_dir: impl FnMut(&std::path::Path) -> bool,
) -> Option<std::path::PathBuf> {
    if is_wsl {
        // ProcessFallback on Windows reflects the host wsl.exe wrapper process,
        // not the Linux shell inside WSL; only trust shell-reported or user CWDs.
        if let Some((path, source)) = live_cwd
            && source != oxideterm_environment::CurrentDirectorySource::ProcessFallback
            && !path.as_os_str().is_empty()
        {
            return Some(path);
        }
        return fallback_cwd.filter(|path| !path.as_os_str().is_empty());
    }
    if let Some((path, _)) = live_cwd
        && !path.as_os_str().is_empty()
        && is_existing_dir(&path)
    {
        return Some(path);
    }
    fallback_cwd.filter(|path| !path.as_os_str().is_empty() && is_existing_dir(path))
}

type SshRouteEndpoint<'a> = (&'a str, u16, &'a str);

fn saved_node_route_matches_endpoints(
    node_router: &NodeRouter,
    node_id: &NodeId,
    proxy_hops: &[SshRouteEndpoint<'_>],
    target: SshRouteEndpoint<'_>,
) -> bool {
    let Ok(path) = node_router.path_to_node(node_id) else {
        return false;
    };
    if path.len() != proxy_hops.len() + 1 {
        return false;
    }

    // A saved-connection index is reusable only while every routed endpoint
    // still matches the current saved profile. Authentication and host-key
    // overrides may change without changing which remote node the path owns.
    path.iter()
        .zip(proxy_hops.iter().copied().chain(std::iter::once(target)))
        .all(
            |(node_id, (expected_host, expected_port, expected_username))| {
                let Some(actual) = node_router.node_metadata(node_id) else {
                    return false;
                };
                actual.host == expected_host
                    && actual.port == expected_port
                    && actual.username == expected_username
            },
        )
}

fn saved_node_can_refresh_credentials(node_router: &NodeRouter, node_id: &NodeId) -> bool {
    node_router.node_state(node_id).is_ok_and(|node| {
        matches!(
            node.state.readiness,
            NodeReadiness::Disconnected | NodeReadiness::Error
        )
    })
}

fn copy_host_key_policy(config: &mut SshConfig, requested: &SshConfig) {
    config.strict_host_key_checking = requested.strict_host_key_checking;
    config.trust_host_key = requested.trust_host_key;
    config
        .expected_host_key_fingerprint
        .clone_from(&requested.expected_host_key_fingerprint);
    config
        .host_key_replacement
        .clone_from(&requested.host_key_replacement);
}

fn saved_node_matches_transport_policy(
    node_router: &NodeRouter,
    node_id: &NodeId,
    requested: &SshConfig,
) -> bool {
    let Some(mut node) = node_router.node_runtime_snapshot(node_id) else {
        return false;
    };
    if saved_node_can_refresh_credentials(node_router, node_id) {
        // This logical node will run a fresh handshake under the user's current trust policy.
        copy_host_key_policy(&mut node.config, requested);
    }
    // ProxyExpansion applies the upstream proxy only to the root transport.
    // Restored routes may also carry it on descendants.
    if node.parent_id.is_some()
        && node.config.upstream_proxy.is_none()
        && requested.upstream_proxy.is_some()
    {
        let mut child = requested.clone();
        child.upstream_proxy = None;
        return node.config.connection_key() == child.connection_key();
    }
    node.config.connection_key() == requested.connection_key()
}

fn saved_node_route_matches_config(
    node_router: &NodeRouter,
    node_id: &NodeId,
    requested_config: &SshConfig,
) -> bool {
    let mut requested_target = requested_config.clone();
    let hops = requested_target.proxy_chain.take().unwrap_or_default();
    if !saved_node_matches_transport_policy(node_router, node_id, &requested_target) {
        return false;
    }
    let Ok(path) = node_router.path_to_node(node_id) else {
        return false;
    };
    // Materialized nodes carry one hop each, not the original embedded chain.
    // Compare each hop's policy as well as the route's endpoint identities.
    if path.len() != hops.len() + 1
        || !path.iter().zip(hops).all(|(id, hop)| {
            saved_node_matches_transport_policy(
                node_router,
                id,
                &ssh_config_from_proxy_hop(hop, requested_config),
            )
        })
    {
        return false;
    }
    let proxy_hops = requested_config
        .proxy_chain
        .as_deref()
        .unwrap_or_default()
        .iter()
        .map(|hop| (hop.host.as_str(), hop.port, hop.username.as_str()))
        .collect::<Vec<_>>();
    saved_node_route_matches_endpoints(
        node_router,
        node_id,
        &proxy_hops,
        (
            requested_config.host.as_str(),
            requested_config.port,
            requested_config.username.as_str(),
        ),
    )
}

pub(in crate::workspace) fn saved_connection_proxy_route<'a>(
    store: &'a oxideterm_connections::ConnectionStore,
    connection: &'a oxideterm_connections::SavedConnection,
) -> Option<Vec<(SshRouteEndpoint<'a>, &'a oxideterm_connections::SavedAuth)>> {
    if !connection.proxy_chain.is_empty() {
        return Some(
            connection
                .proxy_chain
                .iter()
                .map(|hop| {
                    (
                        (hop.host.as_str(), hop.port, hop.username.as_str()),
                        &hop.auth,
                    )
                })
                .collect(),
        );
    }
    let Some(jump_id) = connection.options.jump_host.as_deref() else {
        return Some(Vec::new());
    };
    if jump_id == connection.id {
        return None;
    }
    let jump = store.get(jump_id)?;
    Some(vec![(
        (jump.host.as_str(), jump.port, jump.username.as_str()),
        &jump.auth,
    )])
}

fn saved_node_owner_matches_connection(
    node_router: &NodeRouter,
    node_id: &NodeId,
    saved_connection_id: &str,
) -> bool {
    node_router
        .node_metadata(node_id)
        .is_some_and(|snapshot| snapshot.origin.saved_connection_id() == Some(saved_connection_id))
}

fn indexed_saved_node_matches_connection(
    node_router: &NodeRouter,
    node_id: &NodeId,
    node: &WorkspaceSshNode,
    requested_config: &SshConfig,
    saved_connection_id: &str,
) -> bool {
    saved_node_route_matches_config(node_router, node_id, requested_config)
        && saved_node_owner_matches_connection(node_router, node_id, saved_connection_id)
        && node.saved_connection_id.as_deref() == Some(saved_connection_id)
        && node.endpoint.host == requested_config.host
        && node.endpoint.port == requested_config.port
        && node.endpoint.username == requested_config.username
}

fn reusable_indexed_saved_node_for_config(
    saved_ssh_nodes: &HashMap<String, NodeId>,
    ssh_nodes: &HashMap<NodeId, WorkspaceSshNode>,
    node_router: &NodeRouter,
    saved_connection_id: &str,
    requested_config: &SshConfig,
) -> Option<NodeId> {
    let node_id = saved_ssh_nodes.get(saved_connection_id)?;
    let node = ssh_nodes.get(node_id)?;
    indexed_saved_node_matches_connection(
        node_router,
        node_id,
        node,
        requested_config,
        saved_connection_id,
    )
    .then(|| node_id.clone())
}

pub(in crate::workspace) fn prepare_saved_proxy_reuse(
    index: &mut HashMap<String, NodeId>,
    nodes: &mut HashMap<NodeId, WorkspaceSshNode>,
    router: &NodeRouter,
    store: &ConnectionStore,
    id: &str,
    config: &SshConfig,
    title: &str,
) -> Option<(NodeId, SshConfig)> {
    let Some(target) = reusable_indexed_saved_node_for_config(index, nodes, router, id, config)
    else {
        // Invalidate only the lookup. Historical transports and their consumers keep their owners.
        index.remove(id);
        return None;
    };
    let target_config = updated_saved_node_config_for_connect(router, &target, config)?;
    for node_id in router.path_to_node(&target).ok()? {
        let Some(node) = nodes.get_mut(&node_id) else {
            continue;
        };
        let Some(metadata) = router.node_metadata(&node_id) else {
            continue;
        };
        node.title = if node_id == target {
            new_connection::ssh_connection_display_title(title)
        } else {
            saved_tree_node_title(store, &metadata.origin, &metadata.username, &metadata.host)
        };
        if let Some(profile) = saved_tree_node_profile(store, &metadata.origin) {
            node.terminal_options = profile.options.terminal.clone();
            node.dedicated_new_terminal_connection =
                profile.options.dedicated_new_terminal_connection;
            node.ssh_channel_strategy = profile.options.ssh_channel_strategy;
        } else {
            node.terminal_options = ConnectionTerminalOptions::default();
            node.dedicated_new_terminal_connection = false;
            node.ssh_channel_strategy = SshChannelStrategy::default();
        }
    }
    Some((target, target_config))
}

fn updated_saved_node_config_for_connect(
    node_router: &NodeRouter,
    node_id: &NodeId,
    accepted_config: &SshConfig,
) -> Option<SshConfig> {
    if let Some(hops) = accepted_config
        .proxy_chain
        .as_ref()
        .filter(|hops| !hops.is_empty())
    {
        let path = node_router.path_to_node(node_id).ok()?;
        if path.len() != hops.len() + 1 {
            return None;
        }
        for (id, hop) in path.iter().zip(hops) {
            refresh_saved_node_credentials(
                node_router,
                id,
                &ssh_config_from_proxy_hop(hop.clone(), accepted_config),
            )?;
        }
    }
    refresh_saved_node_credentials(node_router, node_id, accepted_config)
}

fn refresh_saved_node_credentials(
    node_router: &NodeRouter,
    node_id: &NodeId,
    requested: &SshConfig,
) -> Option<SshConfig> {
    let runtime_snapshot = node_router.node_runtime_snapshot(node_id)?;
    let mut config = runtime_snapshot.config;
    if !saved_node_can_refresh_credentials(node_router, node_id) {
        return Some(config);
    }
    // An offline hop owns its own credentials; refresh them before the worker clones its config.
    config.auth = requested.auth.clone();
    config.totp = requested.totp.clone();
    config
        .post_connect_command
        .clone_from(&requested.post_connect_command);
    config
        .pre_connect_command
        .clone_from(&requested.pre_connect_command);
    config.pre_connect_completed = requested.pre_connect_completed;
    copy_host_key_policy(&mut config, requested);
    let action_config = config.clone();
    node_router.upsert_node_with_origin(node_id.clone(), config, runtime_snapshot.origin);
    Some(action_config)
}

fn indexed_saved_node_matches_saved_connection(
    node_router: &NodeRouter,
    store: &oxideterm_connections::ConnectionStore,
    node_id: &NodeId,
    node: &WorkspaceSshNode,
    connection: &oxideterm_connections::SavedConnection,
    saved_connection_id: &str,
) -> bool {
    if connection.id != saved_connection_id {
        return false;
    }
    let Some(proxy_hops) = saved_connection_proxy_route(store, connection) else {
        return false;
    };
    let Ok(path) = node_router.path_to_node(node_id) else {
        return false;
    };
    let runtime = node_router.runtime_store();
    if !path
        .iter()
        .zip(
            proxy_hops
                .iter()
                .map(|(_, auth)| *auth)
                .chain(std::iter::once(&connection.auth)),
        )
        .all(
            |(node, expected)| match runtime.shared_login_credential(node) {
                Some(binding) => binding.matches_saved_auth(store, expected),
                None => expected.shared_credential_id().is_none(),
            },
        )
    {
        return false;
    }
    let endpoints = proxy_hops
        .into_iter()
        .map(|(endpoint, _)| endpoint)
        .collect::<Vec<_>>();
    saved_node_route_matches_endpoints(
        node_router,
        node_id,
        &endpoints,
        (
            connection.host.as_str(),
            connection.port,
            connection.username.as_str(),
        ),
    ) && saved_node_owner_matches_connection(node_router, node_id, saved_connection_id)
        && node.saved_connection_id.as_deref() == Some(saved_connection_id)
        && node.endpoint.host == connection.host
        && node.endpoint.port == connection.port
        && node.endpoint.username == connection.username
}

fn reusable_direct_root_node_for_saved_config(
    node_router: &NodeRouter,
    config: &SshConfig,
    saved_connection_id: &str,
) -> Option<NodeId> {
    // Physical pooling stays registry-owned; one saved profile must not borrow another profile's
    // logical node and terminal consumers merely because their transport endpoints are equal.
    node_router.flatten_tree().into_iter().find_map(|node| {
        let node_id = NodeId::new(node.id);
        let endpoint_matches = node.depth == 0
            && node.host == config.host
            && node.port == config.port
            && node.username == config.username;
        let owner_matches = node_router.node_metadata(&node_id).is_some_and(|snapshot| {
            snapshot
                .origin
                .saved_connection_id()
                .is_none_or(|owner| owner == saved_connection_id)
        });
        let physical_policy_matches =
            saved_node_matches_transport_policy(node_router, &node_id, config);
        (endpoint_matches && owner_matches && physical_policy_matches).then_some(node_id)
    })
}

impl WorkspaceApp {
    pub(crate) fn open_native_connection_handoff(
        &mut self,
        handoff: oxideterm_ssh_launch::NativeConnectionHandoff,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let Some(parent_id) = handoff.audit_parent_id else {
            return self.open_native_connection_launch(handoff.launch, window, cx);
        };
        let context = oxideterm_audit::AuditContext::current().map(|mut context| {
            context.parent_id = Some(parent_id);
            context.source = oxideterm_audit::AuditSource::Cli;
            context
        });
        oxideterm_audit::AuditContext::with_sync_request(context.as_ref(), || {
            let audit = oxideterm_audit::AuditOperation::begin(
                oxideterm_audit::AuditCategory::Connection,
                "connection_dispatch_receive",
                None,
                None,
            );
            let result = self.open_native_connection_launch(handoff.launch, window, cx);
            audit.finish(
                if result.is_ok() {
                    oxideterm_audit::AuditOutcome::Sent
                } else {
                    oxideterm_audit::AuditOutcome::Failed
                },
                oxideterm_audit::AuditEvidence::Dispatch,
                None,
                None,
            );
            result
        })
    }

    pub(crate) fn open_native_connection_launch(
        &mut self,
        launch: NativeConnectionLaunch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        match launch {
            NativeConnectionLaunch::Local(launch) => {
                launch
                    .validate()
                    .map_err(|message| anyhow::anyhow!(message))?;
                let mut config = self.local_terminal_config();
                config.cwd = Some(launch.cwd);
                if let Some(program) = launch.program {
                    config.command = Some(oxideterm_terminal::LocalCommand {
                        program,
                        args: launch.args,
                    });
                    if let Some(path) = launch.path {
                        config.env.insert("PATH".into(), path.to_string());
                    }
                }
                // Keep commands out of tab titles, saved shell identities and split metadata.
                let title = self.local_terminal_tab_title();
                self.create_local_terminal_tab_with_owned_session(config, title, window, cx)
                    .map(|_| ())
            }
            NativeConnectionLaunch::SavedConnection(launch) => {
                self.open_saved_connection_with_sftp(
                    &launch.saved_connection_id,
                    false,
                    TerminalLaunchOrigin::Other,
                    window,
                    cx,
                );
                Ok(())
            }
            NativeConnectionLaunch::Ssh(launch) => self.open_temporary_ssh_launch(launch, cx),
            NativeConnectionLaunch::Telnet(launch) => {
                self.open_temporary_telnet_launch(launch, window, cx)
            }
            NativeConnectionLaunch::Mosh(launch) => self.open_temporary_mosh_launch(launch, cx),
            NativeConnectionLaunch::Et(launch) => self.open_temporary_et_launch(launch, cx),
            NativeConnectionLaunch::RemoteDesktop(launch) => {
                self.open_temporary_remote_desktop_launch(launch, window, cx);
                Ok(())
            }
        }
    }

    fn open_temporary_remote_desktop_launch(
        &mut self,
        launch: TemporaryRemoteDesktopLaunch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let protocol = match launch.protocol {
            RemoteDesktopLaunchProtocol::Rdp => RemoteDesktopProtocol::Rdp,
            RemoteDesktopLaunchProtocol::Vnc => RemoteDesktopProtocol::Vnc,
            RemoteDesktopLaunchProtocol::Spice => RemoteDesktopProtocol::Spice,
        };
        let endpoint = RemoteDesktopEndpoint::new(launch.host, launch.port);
        let profile = RemoteDesktopConnectionProfile {
            pre_connect_command: None,
            id: format!("native-remote-desktop-{}", uuid::Uuid::new_v4()),
            label: format!(
                "{}://{}",
                launch.protocol.scheme(),
                endpoint.format_authority()
            ),
            protocol,
            endpoint,
            transport_endpoint: None,
            shared_folder: None,
            shared_folder_writable: false,
            socks_proxy: None,
            username: launch.username,
            domain: launch.domain,
            credential_ref: None,
            read_only: false,
            session_options: Default::default(),
        };
        // The remote-desktop tab becomes the sole runtime owner of the URI
        // password; it is never copied into the ephemeral profile or a store.
        let password = launch.password.map(RemoteDesktopSecret::from);
        self.open_remote_desktop_connection_tab(profile, password, window, cx);
    }

    pub(in crate::workspace) fn create_local_terminal_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if self.onboarding_disclaimer_locked() {
            return Ok(());
        }
        let terminal_config = self.local_terminal_config();
        let title = self.local_terminal_tab_title();
        self.create_local_terminal_tab_with_config(terminal_config, title, window, cx)
    }

    pub(in crate::workspace) fn create_local_terminal_tab_with_config(
        &mut self,
        terminal_config: LocalPtyConfig,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let (id, _) =
            self.create_local_terminal_tab_with_owned_session(terminal_config, title, window, cx)?;
        self.mark_manual_terminal_created(id, cx);
        Ok(())
    }

    pub(in crate::workspace) fn create_agent_local_terminal_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if self.onboarding_disclaimer_locked() {
            return Ok(());
        }
        self.create_local_terminal_tab_with_owned_session(
            self.local_terminal_config(),
            self.local_terminal_tab_title(),
            window,
            cx,
        )
        .map(|_| ())
    }

    pub(in crate::workspace) fn create_local_terminal_tab_with_owned_session(
        &mut self,
        terminal_config: LocalPtyConfig,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(TerminalSessionId, SharedTerminalSession)> {
        let instance =
            super::super::local_sessions::LocalTerminalInstance::new(&terminal_config, title);
        self.create_terminal_tab_for_pty(terminal_config, instance, None, window, cx)
    }

    pub(in crate::workspace) fn create_discovery_terminal_tab(
        &mut self,
        terminal_config: LocalPtyConfig,
        source: &oxideterm_discovery::DiscoverySource,
        target_label: String,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(TerminalSessionId, SharedTerminalSession)> {
        use super::super::local_sessions::{DiscoveryTerminalDisplay, LocalTerminalInstance};
        // Retain presentation metadata only; the provider launch arguments belong to this PTY.
        let instance = LocalTerminalInstance {
            profile_id: None,
            discovery: Some(DiscoveryTerminalDisplay {
                source_id: source.id.clone(),
                source_name: source.name.clone(),
                target_label,
            }),
            title,
            shell: None,
            cwd: None,
            remove_env: Vec::new(),
        };
        let session =
            self.create_terminal_tab_for_pty(terminal_config, instance, None, window, cx)?;
        self.expanded_ssh_nodes
            .insert(DiscoveryTerminalDisplay::group_id(&source.id));
        Ok(session)
    }

    pub(in crate::workspace) fn new_terminal_in_group(
        &mut self,
        right: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.onboarding_disclaimer_locked() {
            return;
        }
        let config = self.local_terminal_config();
        let instance = super::super::local_sessions::LocalTerminalInstance::new(
            &config,
            self.local_terminal_tab_title(),
        );
        match self.create_terminal_tab_for_pty(config, instance, Some(right), window, cx) {
            Ok((id, _)) => self.mark_manual_terminal_created(id, cx),
            Err(_) => tracing::warn!("Could not start local terminal in tab group"),
        }
    }

    pub(in crate::workspace) fn can_duplicate_terminal_for_tab(
        &self,
        tab_id: TabId,
        cx: &App,
    ) -> bool {
        self.duplicate_target_for_tab(tab_id, cx).is_some()
    }

    pub(in crate::workspace) fn duplicate_active_terminal(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.onboarding_disclaimer_locked() {
            return;
        }
        let Some(tab_id) = self.active_tab_id(cx) else {
            return;
        };
        self.duplicate_terminal_for_tab(tab_id, window, cx);
    }

    pub(in crate::workspace) fn duplicate_terminal_for_tab(
        &mut self,
        tab_id: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.onboarding_disclaimer_locked() {
            return;
        }
        let Some(target) = self.duplicate_target_for_tab(tab_id, cx) else {
            return;
        };
        match target {
            DuplicateTerminalTarget::Local {
                pane_id,
                session_id,
                group,
            } => {
                let (local_config, instance) =
                    self.duplicated_local_terminal_launch(pane_id, session_id, cx);
                if let Some(profile_id) = instance.profile_id.as_deref() {
                    let _ = self
                        .connection_store
                        .mark_local_terminal_profile_used(profile_id);
                }
                match self.create_terminal_tab_for_pty(local_config, instance, group, window, cx) {
                    Ok((new_session_id, _)) => {
                        self.mark_manual_terminal_created(new_session_id, cx);
                    }
                    Err(error) => {
                        tracing::warn!(%error, "could not duplicate local terminal");
                        self.connections.session_manager.update(cx, |manager, cx| {
                            manager.set_status(Some(error.to_string()), cx)
                        });
                    }
                }
            }
            DuplicateTerminalTarget::Ssh {
                pane_id,
                node_id,
                group,
            } => {
                if !self.allow_discovery_channel_request(&node_id, window, cx) {
                    return;
                }
                let Some(title) = self.ssh_nodes.get(&node_id).map(|node| node.title.clone())
                else {
                    return;
                };
                let post_connect_command = self.ssh_node_post_connect_command(&node_id);
                let remote_cwd = self
                    .tab_host
                    .read(cx)
                    .panes()
                    .get(&pane_id)
                    .and_then(|pane| {
                        super::super::terminal_cwd::terminal_cwd_snapshot_from_pane(
                            oxideterm_environment::CurrentDirectoryScope::ssh_node(
                                node_id.0.clone(),
                            ),
                            pane.read(cx),
                        )
                    })
                    .map(|snapshot| snapshot.path().to_string());
                match self.create_ssh_terminal_tab_for_existing_node_in_group(
                    &node_id,
                    post_connect_command,
                    remote_cwd,
                    title,
                    group,
                    window,
                    cx,
                ) {
                    Ok(new_session_id) => {
                        self.mark_manual_terminal_created(new_session_id, cx);
                    }
                    Err(error) => {
                        tracing::warn!(
                            node_id = %node_id.0,
                            %error,
                            "could not duplicate ssh terminal"
                        );
                    }
                }
            }
        }
    }

    fn duplicate_target_for_tab(&self, tab_id: TabId, cx: &App) -> Option<DuplicateTerminalTarget> {
        let tab = self.tab_by_id(tab_id, cx)?;
        let pane_id = tab.active_pane_id?;
        let session_id = tab.root_pane.as_ref()?.session_id_for_pane(pane_id)?;
        let kind = self.terminal_kind_for_pane(pane_id, cx)?;
        let host = self.tab_host.read(cx);
        let group = (!host.is_outside_main_window(tab_id)).then(|| host.in_right_group(tab_id));
        match kind {
            oxideterm_terminal::TerminalSessionKind::LocalPty => {
                let pane = host.panes().get(&pane_id)?;
                // Discovery PTYs require a fresh provider authorization per launch.
                if self
                    .plugin_entity
                    .read(cx)
                    .discovery_terminal(&pane.read(cx).shared_session())
                {
                    return None;
                }
                Some(DuplicateTerminalTarget::Local {
                    pane_id,
                    session_id,
                    group,
                })
            }
            oxideterm_terminal::TerminalSessionKind::SshPty => {
                let node_id = self
                    .workspace_runtime
                    .read(cx)
                    .ssh_terminal_node_id(session_id)?;
                if !self.node_is_ready_for_terminal(&node_id) {
                    return None;
                }
                Some(DuplicateTerminalTarget::Ssh {
                    pane_id,
                    node_id,
                    group,
                })
            }
            _ => None,
        }
    }

    fn duplicated_local_terminal_launch(
        &self,
        pane_id: PaneId,
        session_id: TerminalSessionId,
        cx: &App,
    ) -> (
        LocalPtyConfig,
        super::super::local_sessions::LocalTerminalInstance,
    ) {
        let host = self.tab_host.read(cx);
        let source_instance = host.local_sessions.get(&session_id).cloned();
        let mut local_config = self.local_terminal_config();
        if let Some(instance) = &source_instance {
            local_config.shell = instance.shell.clone();
            local_config.cwd = instance.cwd.clone();
            local_config.remove_env = instance.remove_env.clone();
        }
        let is_wsl = local_config
            .shell
            .as_ref()
            .is_some_and(|shell| shell.id.starts_with("wsl"));
        let live_cwd = host.panes().get(&pane_id).and_then(|pane| {
            super::super::terminal_cwd::terminal_cwd_snapshot_from_pane(
                oxideterm_environment::CurrentDirectoryScope::Local,
                pane.read(cx),
            )
            .map(|snapshot| (std::path::PathBuf::from(snapshot.path()), snapshot.source()))
        });
        local_config.cwd =
            resolve_duplicated_local_cwd(is_wsl, live_cwd, local_config.cwd.take(), |path| {
                path.is_dir()
            });
        let instance = match source_instance {
            Some(mut instance) => {
                instance.cwd = local_config.cwd.clone();
                instance
            }
            None => super::super::local_sessions::LocalTerminalInstance::new(
                &local_config,
                self.local_terminal_tab_title(),
            ),
        };
        (local_config, instance)
    }

    fn create_terminal_tab_for_pty(
        &mut self,
        terminal_config: LocalPtyConfig,
        instance: super::super::local_sessions::LocalTerminalInstance,
        group: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(TerminalSessionId, SharedTerminalSession)> {
        // Shell Launcher selections must use the same tab and pane lifecycle as
        // the default-shell shortcut; only the PTY configuration differs.
        let tab_id = self.alloc_tab_id(cx);
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        let preference_overrides =
            self.terminal_preference_overrides_for_local_shell(terminal_config.shell.as_ref());
        let mut preferences =
            self.prepare_terminal_preferences_for_tab_kind(&TabKind::LocalTerminal, cx);
        preference_overrides.apply_to(&mut preferences);
        let title = instance.title.clone();
        let shared_session = TerminalPane::local_shared_session(terminal_config, &preferences)?;
        let pane = cx.new(|cx| {
            TerminalPane::from_shared_session(shared_session.clone(), preferences, window, cx)
                .expect("failed to initialize terminal view")
                .with_preference_overrides(preference_overrides)
        });
        self.tab_host.update(cx, |host, _| {
            host.local_sessions.insert(session_id, instance);
        });

        self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
        self.refresh_native_plugin_terminal_hooks(cx);
        self.insert_tab_in_group(
            Tab {
                id: tab_id,
                kind: TabKind::LocalTerminal,
                title,
                title_source: TabTitleSource::Static,
                root_pane: Some(PaneNode::leaf(pane_id, session_id)),
                active_pane_id: Some(pane_id),
            },
            group,
            cx,
        );
        self.bind_terminal_location(tab_id, pane_id, session_id, cx);
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        // Creation bypasses sync_active_tab_surface, so node ownership must be
        // re-derived here; otherwise a previously highlighted host row stays
        // lit after the new terminal tab takes over.
        self.sync_active_ssh_node_from_terminal_session(cx);
        self.needs_active_pane_focus = true;
        pane.update(cx, |pane, cx| pane.focus(window, cx));
        self.reveal_active_tab(window, cx);
        cx.notify();
        Ok((session_id, shared_session))
    }

    pub(in crate::workspace) fn create_telnet_terminal_tab(
        &mut self,
        config: TelnetSessionConfig,
        upstream_proxy: SavedUpstreamProxyPolicy,
        terminal_options: ConnectionTerminalOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let title = format!("Telnet {}", config.endpoint_label());
        let session = self.create_telnet_terminal_tab_with_title(
            config,
            upstream_proxy,
            terminal_options,
            title,
            window,
            cx,
        )?;
        self.mark_manual_terminal_created(session, cx);
        Ok(session)
    }

    pub(in crate::workspace) fn create_telnet_terminal_tab_with_title(
        &mut self,
        config: TelnetSessionConfig,
        upstream_proxy: SavedUpstreamProxyPolicy,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        self.create_telnet_terminal_tab_with_login(
            config,
            upstream_proxy,
            None,
            terminal_options,
            title,
            window,
            cx,
        )
    }

    fn create_telnet_terminal_tab_with_login(
        &mut self,
        config: TelnetSessionConfig,
        upstream_proxy: SavedUpstreamProxyPolicy,
        login: Option<oxideterm_terminal::TelnetLoginCredentials>,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        self.create_telnet_terminal_tab_for_connection(
            config,
            upstream_proxy,
            login,
            terminal_options,
            title,
            None,
            window,
            cx,
        )
    }

    pub(in crate::workspace) fn create_telnet_terminal_tab_for_connection(
        &mut self,
        config: TelnetSessionConfig,
        upstream_proxy: SavedUpstreamProxyPolicy,
        login: Option<oxideterm_terminal::TelnetLoginCredentials>,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        connection_attempt_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let runtime_proxy = upstream_proxy_config_from_saved_policy(
            &self.connection_store,
            self.settings_store.settings(),
            &upstream_proxy,
        )
        .map_err(anyhow::Error::msg)?;
        let tab_id = self.alloc_tab_id(cx);
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        let reconnect_terminal_options = terminal_options.clone();
        let reconnect_config = config.clone();
        let connection_attempt_id = connection_attempt_id.unwrap_or_else(|| {
            self.standalone_connections.insert_pending(
                standalone_connections::StandaloneConnectionKind::Telnet,
                title.clone(),
                standalone_connections::StandaloneConnectionLaunch::Telnet {
                    config: reconnect_config,
                    upstream_proxy,
                    terminal_options: reconnect_terminal_options,
                },
            )
        });
        let mut preference_overrides = terminal_preference_overrides(
            terminal_options,
            &self.settings_store.settings().terminal,
        );
        preference_overrides.session_log_context = Some(TerminalSessionLogContext {
            session: title.clone(),
            host: config.host.clone(),
            username: String::new(),
            protocol: "telnet".to_string(),
        });
        let mut preferences =
            self.prepare_terminal_preferences_for_tab_kind(&TabKind::LocalTerminal, cx);
        preferences.command_history = SharedTerminalCommandHistory::default();
        preference_overrides.apply_to(&mut preferences);
        let pane_config = config;
        let pane = cx.new(|cx| {
            TerminalPane::new_telnet_with_login_preferences(
                pane_config,
                login,
                runtime_proxy,
                preferences,
                window,
                cx,
            )
            .expect("failed to initialize Telnet terminal pane")
            .with_preference_overrides(preference_overrides)
        });

        // Telnet is a local transport in the plugin API: it owns no SSH node,
        // but it still participates in the normal tab/pane/session registry.
        self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
        self.refresh_native_plugin_terminal_hooks(cx);
        self.insert_tab(
            Tab {
                id: tab_id,
                kind: TabKind::LocalTerminal,
                title: title,
                title_source: TabTitleSource::Static,
                root_pane: Some(PaneNode::leaf(pane_id, session_id)),
                active_pane_id: Some(pane_id),
            },
            cx,
        );
        self.bind_terminal_location(tab_id, pane_id, session_id, cx);
        let surface = standalone_connections::StandaloneConnectionSurface::Terminal(session_id);
        self.standalone_connections
            .bind_surface_for_attempt(&connection_attempt_id, surface);
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        // Creation bypasses sync_active_tab_surface, so node ownership must be
        // re-derived here; otherwise a previously highlighted host row stays
        // lit after the new terminal tab takes over.
        self.sync_active_ssh_node_from_terminal_session(cx);
        self.needs_active_pane_focus = true;
        pane.update(cx, |pane, cx| pane.focus(window, cx));
        self.reveal_active_tab(window, cx);
        cx.notify();
        Ok(session_id)
    }

    /// Opens a container exec terminal (Docker socket or kube pod). Container
    /// identities are volatile, so records keep the resolved launch config; a
    /// record whose profile or target is reopened reuses its row instead of
    /// stacking a duplicate.
    pub(in crate::workspace) fn create_container_terminal_tab_for_connection(
        &mut self,
        config: oxideterm_docker::ContainerConnectionConfig,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        connection_attempt_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if let Some(id) = connection_attempt_id.as_deref()
            && !self.standalone_connections.is_connecting_attempt(id)
        {
            anyhow::bail!("Container connection attempt is no longer active");
        }
        if matches!(config.launch, oxideterm_docker::ContainerLaunchMode::Files) {
            if let Some(attempt_id) = connection_attempt_id.as_deref() {
                self.standalone_connections.remove_attempt(attempt_id);
            }
            let endpoint_id = Self::container_files_endpoint_id(&config);
            self.container_file_sessions.insert(
                endpoint_id.clone(),
                Arc::new(oxideterm_sftp::ContainerRuntime::new(config)),
            );
            self.open_standalone_sftp_tab_surface(endpoint_id, title, Some("/".to_string()), cx);
            return Ok(());
        }
        // Reopening an identical container target focuses the live session
        // instead of stacking a duplicate tab and active-session row, matching
        // the SSH saved-connection reuse behavior.
        if let Some(session_id) = self
            .tab_host
            .read(cx)
            .container_session_id_matching(&config, cx)
            && self.focus_terminal_session(session_id, window, cx)
        {
            if let Some(attempt_id) = &connection_attempt_id {
                let surface =
                    standalone_connections::StandaloneConnectionSurface::Terminal(session_id);
                self.standalone_connections
                    .adopt_existing_surface_for_attempt(attempt_id, surface);
            }
            return Ok(());
        }
        let tab_id = self.alloc_tab_id(cx);
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        // BLE-style revive: a closed tab leaves its released row until
        // retention prunes it, so a form reopen reuses that row instead of
        // stacking a second active-session record for the same target.
        let connection_attempt_id = match connection_attempt_id {
            Some(attempt_id) => attempt_id,
            None => self
                .standalone_connections
                .released_container_record(&config)
                .and_then(|record_id| self.begin_standalone_reconnect(&record_id, cx))
                .unwrap_or_else(|| {
                    self.standalone_connections.insert_pending(
                        standalone_connections::StandaloneConnectionKind::Container,
                        title.clone(),
                        standalone_connections::StandaloneConnectionLaunch::Container {
                            config: config.clone(),
                            terminal_options: terminal_options.clone(),
                        },
                    )
                }),
        };
        // Sync the resolved identity onto the row (the profile-backed draft is
        // name-keyed) so later reopens match the live pane's config, and keep
        // the row title aligned with the fresh tab label.
        self.standalone_connections.set_attempt_container_config(
            &connection_attempt_id,
            &config,
            &title,
        );
        let mut preference_overrides = terminal_preference_overrides(
            terminal_options,
            &self.settings_store.settings().terminal,
        );
        preference_overrides.session_log_context = Some(TerminalSessionLogContext {
            session: title.clone(),
            host: match &config.engine {
                oxideterm_docker::EngineTarget::DockerSocket { socket_path } => socket_path.clone(),
                oxideterm_docker::EngineTarget::Kube { namespace, .. } => namespace.clone(),
            },
            username: String::new(),
            protocol: "container-exec".to_string(),
        });
        let mut preferences =
            self.prepare_terminal_preferences_for_tab_kind(&TabKind::LocalTerminal, cx);
        // Container shells must not share the user's local shell history.
        preferences.command_history = SharedTerminalCommandHistory::default();
        preference_overrides.apply_to(&mut preferences);
        let pane_config = oxideterm_terminal::DockerExecSessionConfig { connection: config };
        let pane = cx.new(|cx| {
            TerminalPane::new_container_exec_with_preferences(pane_config, preferences, window, cx)
                .expect("failed to initialize container terminal pane")
                .with_preference_overrides(preference_overrides)
        });

        // Same local-transport treatment as Telnet: no SSH node ownership, but
        // full tab/pane/session registry participation.
        self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
        self.refresh_native_plugin_terminal_hooks(cx);
        self.insert_tab(
            Tab {
                id: tab_id,
                kind: TabKind::LocalTerminal,
                title,
                title_source: TabTitleSource::Static,
                root_pane: Some(PaneNode::leaf(pane_id, session_id)),
                active_pane_id: Some(pane_id),
            },
            cx,
        );
        self.bind_terminal_location(tab_id, pane_id, session_id, cx);
        self.mark_manual_terminal_created(session_id, cx);
        let surface = standalone_connections::StandaloneConnectionSurface::Terminal(session_id);
        self.standalone_connections
            .bind_surface_for_attempt(&connection_attempt_id, surface);
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        self.sync_active_ssh_node_from_terminal_session(cx);
        self.needs_active_pane_focus = true;
        pane.update(cx, |pane, cx| pane.focus(window, cx));
        self.reveal_active_tab(window, cx);
        cx.notify();
        Ok(())
    }

    fn container_files_endpoint_id(config: &oxideterm_docker::ContainerConnectionConfig) -> String {
        let engine_key = match &config.engine {
            oxideterm_docker::EngineTarget::DockerSocket { socket_path } => {
                format!("docker:{socket_path}")
            }
            oxideterm_docker::EngineTarget::Kube { context, namespace } => format!(
                "kube:{}:{namespace}",
                context.as_deref().unwrap_or("default")
            ),
        };
        match config.pod_container.as_deref() {
            Some(container) => format!("{engine_key}:{}:{container}", config.container_id),
            None => format!("{engine_key}:{}", config.container_id),
        }
    }

    pub(in crate::workspace) fn create_serial_terminal_tab(
        &mut self,
        config: SerialSessionConfig,
        name: &str,
        terminal_options: ConnectionTerminalOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let title = if name.trim().is_empty() {
            format!("Serial {}", config.port_path)
        } else {
            name.trim().to_owned()
        };
        self.create_serial_terminal_tab_with_title(config, terminal_options, title, window, cx)
    }

    pub(in crate::workspace) fn create_serial_terminal_tab_with_title(
        &mut self,
        config: SerialSessionConfig,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        self.create_serial_terminal_tab_for_connection(
            config,
            terminal_options,
            title,
            None,
            window,
            cx,
        )
    }

    pub(in crate::workspace) fn create_serial_terminal_tab_for_connection(
        &mut self,
        config: SerialSessionConfig,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        connection_attempt_id: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let tab_id = self.alloc_tab_id(cx);
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        let reconnect_config = config.clone();
        let reconnect_terminal_options = terminal_options.clone();
        let connection_attempt_id = connection_attempt_id.unwrap_or_else(|| {
            self.standalone_connections.insert_pending(
                standalone_connections::StandaloneConnectionKind::Serial,
                title.clone(),
                standalone_connections::StandaloneConnectionLaunch::Serial {
                    config: reconnect_config,
                    terminal_options: reconnect_terminal_options,
                },
            )
        });
        let mut preferences =
            self.prepare_terminal_preferences_for_tab_kind(&TabKind::LocalTerminal, cx);
        // Device commands must not share the user's local shell history.
        preferences.command_history = SharedTerminalCommandHistory::default();
        let mut preference_overrides = terminal_preference_overrides(
            terminal_options,
            &self.settings_store.settings().terminal,
        );
        preference_overrides.session_log_context = Some(TerminalSessionLogContext {
            session: title.clone(),
            host: config.port_path.clone(),
            username: String::new(),
            protocol: "serial".to_string(),
        });
        preference_overrides.apply_to(&mut preferences);
        let pane_config = config.clone();
        let serial_session = match TerminalPane::open_serial_session_with_preferences(
            config.clone(),
            &preferences,
        ) {
            Ok(session) => session,
            Err(error) => {
                self.standalone_connections
                    .mark_attempt_error(&connection_attempt_id);
                cx.notify();
                return Err(error);
            }
        };
        let pane = cx.new(|cx| {
            TerminalPane::from_shared_session(serial_session, preferences, window, cx)
                .expect("failed to initialize pre-opened Serial terminal pane")
                .with_serial_session_config(pane_config)
                .with_preference_overrides(preference_overrides)
        });

        // Serial owns no SSH node and must not expose SFTP, forwarding, or ProxyJump.
        self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
        self.serial_terminal_configs.insert(session_id, config);
        self.refresh_native_plugin_terminal_hooks(cx);
        self.insert_tab(
            Tab {
                id: tab_id,
                kind: TabKind::LocalTerminal,
                title: title,
                title_source: TabTitleSource::Static,
                root_pane: Some(PaneNode::leaf(pane_id, session_id)),
                active_pane_id: Some(pane_id),
            },
            cx,
        );
        self.bind_terminal_location(tab_id, pane_id, session_id, cx);
        self.mark_manual_terminal_created(session_id, cx);
        let surface = standalone_connections::StandaloneConnectionSurface::Terminal(session_id);
        self.standalone_connections
            .bind_surface_for_attempt(&connection_attempt_id, surface);
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        // Creation bypasses sync_active_tab_surface, so node ownership must be
        // re-derived here; otherwise a previously highlighted host row stays
        // lit after the new terminal tab takes over.
        self.sync_active_ssh_node_from_terminal_session(cx);
        self.needs_active_pane_focus = true;
        pane.update(cx, |pane, cx| pane.focus(window, cx));
        self.reveal_active_tab(window, cx);
        cx.notify();
        Ok(session_id)
    }

    pub(in crate::workspace) fn create_ble_terminal_tab(
        &mut self,
        config: BleSessionConfig,
        adapter_guard: Option<oxideterm_ble::BleAdapterGuard>,
        resolved_link: Option<oxideterm_terminal::BleResolvedLink>,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let tab_id = self.alloc_tab_id(cx);
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        let mut preference_overrides = terminal_preference_overrides(
            terminal_options,
            &self.settings_store.settings().terminal,
        );
        preference_overrides.session_log_context = Some(TerminalSessionLogContext {
            session: title.clone(),
            host: config.device_label.clone(),
            username: String::new(),
            protocol: "ble".to_string(),
        });
        let mut preferences =
            self.prepare_terminal_preferences_for_tab_kind(&TabKind::LocalTerminal, cx);
        // BLE device commands must not share the user's local shell history.
        preferences.command_history = SharedTerminalCommandHistory::default();
        preference_overrides.apply_to(&mut preferences);
        let pane = cx.new(|cx| {
            TerminalPane::new_ble_with_preferences(
                config.clone(),
                adapter_guard,
                resolved_link,
                preferences,
                window,
                cx,
                self.i18n.clone(),
            )
            .expect("failed to initialize BLE terminal pane")
            .with_preference_overrides(preference_overrides)
        });

        // BLE owns no SSH node and is intentionally not persistable. GATT
        // handle publishing and plugin hook refresh happen inside the shared
        // registration funnel.
        self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
        self.insert_tab(
            Tab {
                id: tab_id,
                kind: TabKind::LocalTerminal,
                title: title,
                title_source: TabTitleSource::Static,
                root_pane: Some(PaneNode::leaf(pane_id, session_id)),
                active_pane_id: Some(pane_id),
            },
            cx,
        );
        self.bind_terminal_location(tab_id, pane_id, session_id, cx);
        self.mark_manual_terminal_created(session_id, cx);
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        // Creation bypasses sync_active_tab_surface, so node ownership must be
        // re-derived here; otherwise a previously highlighted host row stays
        // lit after the new terminal tab takes over.
        self.sync_active_ssh_node_from_terminal_session(cx);
        self.needs_active_pane_focus = true;
        pane.update(cx, |pane, cx| pane.focus(window, cx));
        self.reveal_active_tab(window, cx);
        cx.notify();
        Ok(session_id)
    }

    pub(in crate::workspace) fn create_mosh_terminal_tab_for_connection(
        &mut self,
        mut config: MoshTerminalConfig,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        connection_attempt_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let tab_id = self.alloc_tab_id(cx);
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        // The bootstrap consumer identifier is local runtime metadata, not a remote session name.
        config.bootstrap.session_id = format!("mosh-{}", session_id.0);
        let mut preferences =
            self.prepare_terminal_preferences_for_tab_kind(&TabKind::MoshTerminal, cx);
        let mut preference_overrides = terminal_preference_overrides(
            terminal_options,
            &self.settings_store.settings().terminal,
        );
        preference_overrides.session_log_context = Some(TerminalSessionLogContext {
            session: title.clone(),
            host: String::new(),
            username: String::new(),
            protocol: "mosh".to_string(),
        });
        preference_overrides.apply_to(&mut preferences);
        let pane = cx.new(|cx| {
            TerminalPane::new_mosh_with_preferences(config, preferences, window, cx)
                .expect("failed to initialize Mosh terminal pane")
                .with_preference_overrides(preference_overrides)
        });

        // Mosh owns one UDP terminal and deliberately has no SSH node capabilities.
        self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
        self.refresh_native_plugin_terminal_hooks(cx);
        self.insert_tab(
            Tab {
                id: tab_id,
                kind: TabKind::MoshTerminal,
                title: title,
                title_source: TabTitleSource::Static,
                root_pane: Some(PaneNode::leaf(pane_id, session_id)),
                active_pane_id: Some(pane_id),
            },
            cx,
        );
        self.bind_terminal_location(tab_id, pane_id, session_id, cx);
        let surface = standalone_connections::StandaloneConnectionSurface::Terminal(session_id);
        self.standalone_connections
            .bind_surface_for_attempt(&connection_attempt_id, surface);
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        // Creation bypasses sync_active_tab_surface, so node ownership must be
        // re-derived here; otherwise a previously highlighted host row stays
        // lit after the new terminal tab takes over.
        self.sync_active_ssh_node_from_terminal_session(cx);
        self.needs_active_pane_focus = true;
        pane.update(cx, |pane, cx| pane.focus(window, cx));
        self.reveal_active_tab(window, cx);
        cx.notify();
        Ok(session_id)
    }

    pub(in crate::workspace) fn create_et_terminal_tab_for_connection(
        &mut self,
        mut config: EtTerminalConfig,
        terminal_options: ConnectionTerminalOptions,
        title: String,
        connection_attempt_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let tab_id = self.alloc_tab_id(cx);
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        // The bootstrap consumer identifier is local runtime metadata, not a remote session name.
        config.bootstrap.session_id = format!("et-{}", session_id.0);
        let mut preferences =
            self.prepare_terminal_preferences_for_tab_kind(&TabKind::EtTerminal, cx);
        let mut preference_overrides = terminal_preference_overrides(
            terminal_options,
            &self.settings_store.settings().terminal,
        );
        preference_overrides.session_log_context = Some(TerminalSessionLogContext {
            session: title.clone(),
            host: String::new(),
            username: String::new(),
            protocol: "et".to_string(),
        });
        preference_overrides.apply_to(&mut preferences);
        let pane = cx.new(|cx| {
            TerminalPane::new_et_with_preferences(config, preferences, window, cx)
                .expect("failed to initialize Eternal Terminal pane")
                .with_preference_overrides(preference_overrides)
        });

        // ET uses SSH only for bootstrap and does not register a workspace SSH node.
        self.register_terminal_pane(pane_id, session_id, pane.clone(), window, cx);
        self.refresh_native_plugin_terminal_hooks(cx);
        self.insert_tab(
            Tab {
                id: tab_id,
                kind: TabKind::EtTerminal,
                title: title,
                title_source: TabTitleSource::Static,
                root_pane: Some(PaneNode::leaf(pane_id, session_id)),
                active_pane_id: Some(pane_id),
            },
            cx,
        );
        self.bind_terminal_location(tab_id, pane_id, session_id, cx);
        let surface = standalone_connections::StandaloneConnectionSurface::Terminal(session_id);
        self.standalone_connections
            .bind_surface_for_attempt(connection_attempt_id, surface);
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        // Creation bypasses sync_active_tab_surface, so node ownership must be
        // re-derived here; otherwise a previously highlighted host row stays
        // lit after the new terminal tab takes over.
        self.sync_active_ssh_node_from_terminal_session(cx);
        self.needs_active_pane_focus = true;
        pane.update(cx, |pane, cx| pane.focus(window, cx));
        self.reveal_active_tab(window, cx);
        cx.notify();
        Ok(session_id)
    }

    pub(in crate::workspace) fn resolve_open_sftp_on_connect(
        &self,
        saved_connection_id: Option<&str>,
        ctrl_override: bool,
    ) -> bool {
        let global = self.settings_store.settings().sftp.auto_open_on_connect;
        saved_connection_id
            .and_then(|id| self.connection_store.get(id))
            .map_or(ctrl_override || global, |connection| {
                connection.options.ssh_tools.sftp
                    && (ctrl_override || connection.options.resolves_open_sftp_on_connect(global))
            })
    }

    pub(in crate::workspace) fn open_or_create_saved_ssh_terminal_tab(
        &mut self,
        saved_connection_id: String,
        origin: TerminalLaunchOrigin,
        config: SshConfig,
        title: String,
        mut auth_save_target: Option<new_connection::SavedAuthSaveTarget>,
        open_sftp_on_connect_override: bool,
        preflight: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let open_sftp_on_connect = self.resolve_open_sftp_on_connect(
            Some(&saved_connection_id),
            open_sftp_on_connect_override,
        );
        let (
            saved_terminal_options,
            saved_dedicated_new_terminal_connection,
            saved_ssh_channel_strategy,
        ) = self
            .connection_store
            .get(&saved_connection_id)
            .map(|connection| {
                (
                    connection.options.terminal.clone(),
                    connection.options.dedicated_new_terminal_connection,
                    connection.options.ssh_channel_strategy,
                )
            })
            .unwrap_or_default();
        let indexed_node_id = self.saved_ssh_nodes.get(&saved_connection_id).cloned();
        if let Some(node_id) = reusable_indexed_saved_node_for_config(
            &self.saved_ssh_nodes,
            &self.ssh_nodes,
            &self.node_router,
            &saved_connection_id,
            &config,
        ) {
            self.associate_existing_node_with_saved_connection(&node_id, &saved_connection_id);
            self.sync_saved_ssh_tools(cx);
            self.arm_saved_auth_save(&node_id, auth_save_target.take());
            if let Some(node) = self.ssh_nodes.get_mut(&node_id) {
                node.terminal_options = saved_terminal_options.clone();
                node.dedicated_new_terminal_connection = saved_dedicated_new_terminal_connection;
                node.ssh_channel_strategy = saved_ssh_channel_strategy;
            }
            if self.ssh_nodes.contains_key(&node_id) {
                let node_config = self
                    .config_for_reused_saved_node(&node_id, &config)
                    .ok_or_else(|| {
                        anyhow::anyhow!("SSH node {} has no runtime config", node_id.0)
                    })?;
                // Tauri passes the saved connection's current post-connect command
                // to createTerminalForNode even when the live node already exists.
                let post_connect_command = config.post_connect_command.clone();
                self.queue_ssh_terminal_tab_for_node_with_mark_used(
                    origin,
                    node_id,
                    SshOpenPreflight::Verified(preflight),
                    post_connect_command,
                    node_config,
                    title,
                    Some(saved_connection_id.clone()),
                    Some(saved_connection_id.clone()),
                    None,
                    open_sftp_on_connect,
                    window,
                    cx,
                )?;
                return Ok(());
            }
        }
        if indexed_node_id.is_some() {
            // Keep an already-running historical node alive for its existing
            // consumers, but never let a stale saved-profile index route a new tab.
            self.saved_ssh_nodes.remove(&saved_connection_id);
        }

        if config
            .proxy_chain
            .as_ref()
            .is_some_and(|chain| !chain.is_empty())
        {
            // Tauri does not represent a saved proxy chain as one target node
            // with an embedded proxy_chain. It expands each hop into the
            // SessionTree and then connects the target through its ancestors.
            let expansion =
                self.expand_ssh_connection_tree(Some(&saved_connection_id), config, title.clone())?;
            let target_config = self
                .node_router
                .node_runtime_snapshot(&expansion.target_node_id)
                .map(|snapshot| snapshot.config)
                .ok_or_else(|| anyhow::anyhow!("target node was not materialized"))?;
            let target_node_id = expansion.target_node_id;
            self.arm_saved_auth_save(&target_node_id, auth_save_target.take());
            if let Some(node) = self.ssh_nodes.get_mut(&target_node_id) {
                node.terminal_options = saved_terminal_options;
                node.dedicated_new_terminal_connection = saved_dedicated_new_terminal_connection;
                node.ssh_channel_strategy = saved_ssh_channel_strategy;
            }
            let post_connect_command = target_config.post_connect_command.clone();
            self.queue_ssh_terminal_tab_for_node_with_mark_used(
                origin,
                target_node_id,
                SshOpenPreflight::Verified(preflight),
                post_connect_command,
                target_config,
                title,
                Some(saved_connection_id.clone()),
                Some(saved_connection_id.clone()),
                None,
                open_sftp_on_connect,
                window,
                cx,
            )?;
            return Ok(());
        } else {
            if let Some(existing_node_id) = reusable_direct_root_node_for_saved_config(
                &self.node_router,
                &config,
                &saved_connection_id,
            ) {
                self.ensure_workspace_ssh_node_from_runtime(&existing_node_id);
                self.arm_saved_auth_save(&existing_node_id, auth_save_target.take());
                self.associate_existing_node_with_saved_connection(
                    &existing_node_id,
                    &saved_connection_id,
                );
                self.sync_saved_ssh_tools(cx);
                if let Some(node) = self.ssh_nodes.get_mut(&existing_node_id) {
                    node.terminal_options = saved_terminal_options.clone();
                    node.dedicated_new_terminal_connection =
                        saved_dedicated_new_terminal_connection;
                    node.ssh_channel_strategy = saved_ssh_channel_strategy;
                }
                if let Some((node_title, node_saved_connection_id)) = self
                    .ssh_nodes
                    .get(&existing_node_id)
                    .map(|node| (node.title.clone(), node.saved_connection_id.clone()))
                {
                    // This branch reuses a root node only because the user
                    // explicitly opened this saved connection. The association
                    // above gives every terminal on that reused node one owner
                    // without letting sudo helper code infer one from host text.
                    let node_config = self
                        .config_for_reused_saved_node(&existing_node_id, &config)
                        .ok_or_else(|| {
                            anyhow::anyhow!("SSH node {} has no runtime config", existing_node_id.0)
                        })?;
                    // Tauri reuses the existing direct root node but still
                    // applies the saved connection's current terminal command.
                    let post_connect_command = config.post_connect_command.clone();
                    self.queue_ssh_terminal_tab_for_node_with_mark_used(
                        origin,
                        existing_node_id,
                        SshOpenPreflight::Verified(preflight),
                        post_connect_command,
                        node_config,
                        node_title,
                        node_saved_connection_id,
                        Some(saved_connection_id.clone()),
                        None,
                        open_sftp_on_connect,
                        window,
                        cx,
                    )?;
                    return Ok(());
                }
            }
            let node_id = self.materialize_ssh_root_node(
                config.clone(),
                title.clone(),
                Some(saved_connection_id.clone()),
            );
            self.arm_saved_auth_save(&node_id, auth_save_target.take());
            if let Some(node) = self.ssh_nodes.get_mut(&node_id) {
                node.terminal_options = saved_terminal_options;
                node.dedicated_new_terminal_connection = saved_dedicated_new_terminal_connection;
                node.ssh_channel_strategy = saved_ssh_channel_strategy;
            }
            let cleanup_node_id = node_id.clone();
            let post_connect_command = config.post_connect_command.clone();
            let result = self.queue_ssh_terminal_tab_for_node_with_mark_used(
                origin,
                node_id,
                SshOpenPreflight::Verified(preflight),
                post_connect_command,
                config,
                title,
                Some(saved_connection_id.clone()),
                Some(saved_connection_id.clone()),
                None,
                open_sftp_on_connect,
                window,
                cx,
            );
            if result.is_ok() {
                self.workspace_runtime.update(cx, |runtime, _cx| {
                    runtime.mark_pending_ssh_terminal_open_cleanup(
                        &cleanup_node_id,
                        cleanup_node_id.clone(),
                    );
                });
            }
            result
        }
    }

    pub(in crate::workspace) fn associate_existing_node_with_saved_connection(
        &mut self,
        node_id: &NodeId,
        saved_connection_id: &str,
    ) {
        let saved_connection_id = saved_connection_id.trim();
        if saved_connection_id.is_empty() {
            return;
        }
        let attached = self
            .ssh_nodes
            .get_mut(node_id)
            .is_some_and(|node| attach_saved_owner_to_reused_ssh_node(node, saved_connection_id));
        let owned_by_saved_connection = self
            .ssh_nodes
            .get(node_id)
            .is_some_and(|node| node.saved_connection_id.as_deref() == Some(saved_connection_id));
        if !attached && !owned_by_saved_connection {
            return;
        }

        let saved_connection_id = saved_connection_id.trim().to_string();
        self.saved_ssh_nodes
            .insert(saved_connection_id.clone(), node_id.clone());
        let runtime_origin_needs_owner =
            self.node_router
                .node_metadata(node_id)
                .is_some_and(|snapshot| {
                    snapshot.origin.saved_connection_id() != Some(saved_connection_id.as_str())
                        && snapshot.origin.ssh_tools_profile_id()
                            != Some(saved_connection_id.as_str())
                });
        if attached || runtime_origin_needs_owner {
            // This is an explicit saved-connection open that reaches an
            // existing node. Promote runtime origin so persisted node ownership
            // and SSH privilege scope agree after restart.
            let _ = self.node_router.update_node_origin(
                node_id,
                NodeOrigin::Restored {
                    saved_connection_id,
                },
            );
        }
        if attached || runtime_origin_needs_owner {
            self.persist_session_tree_snapshot();
        }
    }

    fn config_for_reused_saved_node(
        &mut self,
        node_id: &NodeId,
        accepted_config: &SshConfig,
    ) -> Option<SshConfig> {
        updated_saved_node_config_for_connect(&self.node_router, node_id, accepted_config)
    }

    fn saved_terminal_for_node(
        &self,
        node_id: &NodeId,
        cx: &App,
    ) -> Option<(TerminalSessionId, Entity<TerminalPane>)> {
        // The saved route already selected the node. Prefer a live consumer over an
        // older exited shell, preserving session order among equivalent candidates.
        self.workspace_runtime
            .read(cx)
            .ssh_terminal_session_ids_for_node(node_id)
            .into_iter()
            .filter_map(|id| {
                self.terminal_pane_for_session(id, cx)
                    .map(|pane| (id, pane))
            })
            .min_by_key(|(_, pane)| {
                let pane = pane.read(cx);
                if pane.ssh_reconnect_starting() {
                    1
                } else if pane.lifecycle().is_running() {
                    0
                } else {
                    2
                }
            })
    }

    pub(in crate::workspace) fn try_reuse_active_saved_connection_terminal(
        &mut self,
        saved_connection_id: &str,
        connection: &oxideterm_connections::SavedConnection,
        open_sftp_on_connect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some((node_id, session_id)) = self.ssh_nodes.iter().find_map(|(node_id, node)| {
            // Missing credentials may focus only the terminal already owned by
            // this exact saved route; endpoint equality cannot establish ownership.
            let matching_saved_node = indexed_saved_node_matches_saved_connection(
                &self.node_router,
                &self.connection_store,
                node_id,
                node,
                connection,
                saved_connection_id,
            );
            if !matching_saved_node || !self.node_is_ready_for_terminal(node_id) {
                return None;
            }
            let (session, pane) = self.saved_terminal_for_node(node_id, cx)?;
            let pane = pane.read(cx);
            (pane.lifecycle().is_running() || pane.ssh_reconnect_starting())
                .then(|| (node_id.clone(), session))
        }) else {
            return false;
        };

        if !self.focus_terminal_session(session_id, window, cx) {
            return false;
        }
        let _ = self.connection_store.mark_used(saved_connection_id);
        self.maybe_open_sftp_after_terminal_open(
            &node_id,
            session_id,
            open_sftp_on_connect,
            window,
            cx,
        );
        true
    }

    pub(in crate::workspace) fn indexed_saved_ssh_node_for_connection(
        &self,
        saved_connection_id: &str,
        connection: &oxideterm_connections::SavedConnection,
    ) -> Option<NodeId> {
        let node_id = self.saved_ssh_nodes.get(saved_connection_id)?;
        let node = self.ssh_nodes.get(node_id)?;
        indexed_saved_node_matches_saved_connection(
            &self.node_router,
            &self.connection_store,
            node_id,
            node,
            connection,
            saved_connection_id,
        )
        .then(|| node_id.clone())
    }

    pub(in crate::workspace) fn materialize_ssh_root_node(
        &mut self,
        config: SshConfig,
        title: String,
        saved_connection_id: Option<String>,
    ) -> NodeId {
        let indexed_node_id = saved_connection_id
            .as_ref()
            .and_then(|saved_connection_id| self.saved_ssh_nodes.get(saved_connection_id))
            .cloned();
        if let Some(saved_connection_id) = saved_connection_id.as_ref()
            && let Some(node_id) = reusable_indexed_saved_node_for_config(
                &self.saved_ssh_nodes,
                &self.ssh_nodes,
                &self.node_router,
                saved_connection_id,
                &config,
            )
            && self
                .config_for_reused_saved_node(&node_id, &config)
                .is_some()
        {
            self.associate_existing_node_with_saved_connection(&node_id, saved_connection_id);
            return node_id;
        }
        if indexed_node_id.is_some()
            && let Some(saved_connection_id) = saved_connection_id.as_ref()
        {
            // Every direct caller, including gateway and public API paths, must
            // invalidate stale routing before materializing a replacement node.
            self.saved_ssh_nodes.remove(saved_connection_id);
        }

        let node_id = next_available_ssh_root_node_id(&mut self.next_ssh_node_id, |node_id| {
            self.node_router.contains_node(node_id) || self.ssh_nodes.contains_key(node_id)
        });
        let origin = saved_connection_id
            .as_ref()
            .map(|id| NodeOrigin::Restored {
                saved_connection_id: id.clone(),
            })
            .unwrap_or(NodeOrigin::Direct);
        let ui_node = WorkspaceSshNode::new(
            saved_connection_id.clone(),
            &config,
            title,
            Vec::new(),
            NodeReadiness::Disconnected,
        );
        self.node_router
            .upsert_node_with_origin(node_id.clone(), config, origin);
        self.ssh_nodes.insert(node_id.clone(), ui_node);
        if let Some(saved_connection_id) = saved_connection_id {
            self.saved_ssh_nodes
                .insert(saved_connection_id, node_id.clone());
        }
        self.persist_session_tree_snapshot();
        node_id
    }

    pub(crate) fn open_temporary_ssh_launch(
        &mut self,
        launch: TemporarySshLaunch,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let title = launch.title();
        let auth = match launch.password {
            Some(password) => AuthMethod::password_secret(password),
            None => AuthMethod::Agent,
        };
        let config = SshConfig {
            host: launch.host,
            port: launch.port,
            username: launch.username,
            auth,
            strict_host_key_checking: true,
            ..SshConfig::default()
        };
        // CLI launches must ask for host-key trust before starting the node-owned
        // transport, just like an unsaved connection opened from the UI.
        self.start_ssh_preflight(config, title, SshConnectionIntent::ConnectTemporary, cx);
        cx.notify();
        Ok(())
    }

    pub(in crate::workspace) fn connect_verified_temporary_ssh(
        &mut self,
        config: SshConfig,
        title: String,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let node_id = self.materialize_ssh_root_node(config, title.clone(), None);
        let open_sftp_on_connect = self.resolve_open_sftp_on_connect(None, false);
        let queue_outcome = self.workspace_runtime.update(cx, |runtime, runtime_cx| {
            runtime.queue_ssh_terminal_open(
                runtime_entity::PendingSshTerminalOpen {
                    origin: TerminalLaunchOrigin::Other,
                    reconnect_session_id: None,
                    node_id: node_id.clone(),
                    post_connect_command: None,
                    mark_used_connection_id: None,
                    save_after_open: None,
                    cleanup_node_id: Some(node_id.clone()),
                    title,
                    open_sftp_on_connect,
                },
                runtime_cx,
            )
        });
        if queue_outcome == runtime_entity::QueueSshTerminalOpenOutcome::WorkspaceShuttingDown {
            return Err(anyhow::anyhow!("workspace runtime is shutting down"));
        }
        self.ensure_node_connection_started(&node_id, cx);
        cx.notify();
        Ok(())
    }

    fn open_temporary_telnet_launch(
        &mut self,
        launch: TemporaryTelnetLaunch,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let title = launch.title();
        let config = TelnetSessionConfig {
            pre_connect_command: None,
            line_endings: Default::default(),
            host: launch.host,
            port: launch.port,
        };
        let login = launch.username.map(|username| {
            // URI user information is consumed by the Telnet worker and never enters the store.
            oxideterm_terminal::TelnetLoginCredentials {
                username,
                password: launch.password,
            }
        });
        self.create_telnet_terminal_tab_with_login(
            config,
            SavedUpstreamProxyPolicy::Direct,
            login,
            ConnectionTerminalOptions::default(),
            title,
            window,
            cx,
        )?;
        Ok(())
    }

    fn open_temporary_mosh_launch(
        &mut self,
        launch: TemporaryMoshLaunch,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let title = launch.title();
        let auth = match launch.password {
            Some(password) => AuthMethod::password_secret(password),
            None => AuthMethod::Agent,
        };
        let config = SshConfig {
            host: launch.host,
            port: launch.ssh_port,
            username: launch.username,
            auth,
            strict_host_key_checking: true,
            ..SshConfig::default()
        };
        self.start_ssh_preflight(
            config,
            title,
            SshConnectionIntent::Mosh(MoshConnectionOptions {
                origin: TerminalLaunchOrigin::Other,
                saved_profile_id: None,
                server_executable: oxideterm_mosh::DEFAULT_MOSH_SERVER_EXECUTABLE.to_string(),
                default_project_directory: None,
                udp_host_override: None,
                udp_port: SavedMoshUdpPortSelection::Automatic,
                ip_family: SavedMoshIpFamily::Auto,
                prediction: MoshPredictionMode::Adaptive,
                locale: None,
                terminal: ConnectionTerminalOptions::default(),
                public_mcp_open_token: None,
                runtime_connection_attempt_id: None,
            }),
            cx,
        );
        cx.notify();
        Ok(())
    }

    fn open_temporary_et_launch(
        &mut self,
        launch: TemporaryEtLaunch,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let title = launch.title();
        let auth = match launch.password {
            Some(password) => AuthMethod::password_secret(password),
            None => AuthMethod::Agent,
        };
        let config = SshConfig {
            host: launch.host,
            port: launch.ssh_port,
            username: launch.username,
            auth,
            strict_host_key_checking: true,
            ..SshConfig::default()
        };
        self.start_ssh_preflight(
            config,
            title,
            SshConnectionIntent::Et(EtConnectionOptions {
                origin: TerminalLaunchOrigin::Other,
                saved_profile_id: None,
                et_port: launch.et_port,
                et_host_override: None,
                server_executable: oxideterm_et::DEFAULT_ETTERMINAL_EXECUTABLE.to_string(),
                server_fifo: None,
                ip_family: oxideterm_connections::EtIpFamily::Auto,
                disconnect_timeout_secs: None,
                jumphost: launch.jumphost.map(|jump| {
                    EtJumphostConnectionOptions::new(
                        jump.et_port,
                        SshConfig {
                            host: jump.host,
                            port: jump.ssh_port,
                            username: jump.username,
                            auth: AuthMethod::Agent,
                            strict_host_key_checking: true,
                            ..SshConfig::default()
                        },
                        oxideterm_et::DEFAULT_ETTERMINAL_EXECUTABLE.to_string(),
                        None,
                    )
                }),
                tunnels: Vec::new(),
                reverse_tunnels: Vec::new(),
                post_connect_command: None,
                default_project_directory: None,
                terminal: ConnectionTerminalOptions::default(),
                public_mcp_open_token: None,
                runtime_connection_attempt_id: None,
            }),
            cx,
        );
        cx.notify();
        Ok(())
    }

    pub(in crate::workspace) fn expand_ssh_connection_tree(
        &mut self,
        saved_connection_id: Option<&str>,
        mut config: SshConfig,
        target_title: String,
    ) -> Result<NodeTreeExpansion> {
        let proxy_chain = config.proxy_chain.take().unwrap_or_default();
        // Consume the detached chain so runtime authentication material is not cloned.
        let hops = proxy_chain
            .into_iter()
            .map(|hop| ssh_config_from_proxy_hop(hop, &config))
            .collect::<Vec<_>>();
        let expansion = match saved_connection_id {
            Some(id) => self.node_router.expand_manual_preset(id, hops, config)?,
            None => self.node_router.expand_temporary_chain(hops, config)?,
        };
        self.register_expanded_tree_nodes(saved_connection_id, &expansion, target_title);
        self.persist_session_tree_snapshot();
        Ok(expansion)
    }

    pub(in crate::workspace) fn expand_saved_connection_tree_under_parent(
        &mut self,
        parent_node_id: NodeId,
        saved_connection_id: &str,
        mut config: SshConfig,
        target_title: String,
    ) -> Result<NodeTreeExpansion> {
        let proxy_chain = config.proxy_chain.take().unwrap_or_default();
        // Consume the detached chain so runtime authentication material is not cloned.
        let hops = proxy_chain
            .into_iter()
            .map(|hop| ssh_config_from_proxy_hop(hop, &config))
            .collect::<Vec<_>>();
        let expansion = self.node_router.expand_manual_preset_under_parent(
            parent_node_id.clone(),
            saved_connection_id,
            hops,
            config,
        )?;
        self.register_expanded_tree_nodes(None, &expansion, target_title);
        self.expanded_ssh_nodes.insert(parent_node_id);
        for node_id in &expansion.path_node_ids {
            self.expanded_ssh_nodes.insert(node_id.clone());
        }
        // A saved next hop is scoped to its current parent node. Keep the
        // per-node saved id, but do not replace the root saved-connection
        // reuse index with a context-specific child path.
        self.persist_session_tree_snapshot();
        Ok(expansion)
    }

    fn register_expanded_tree_nodes(
        &mut self,
        index_saved_target: Option<&str>,
        expansion: &NodeTreeExpansion,
        target_title: String,
    ) {
        for node_id in &expansion.path_node_ids {
            let Some(snapshot) = self.node_router.node_metadata(node_id) else {
                continue;
            };
            let title = if node_id == &expansion.target_node_id {
                new_connection::ssh_connection_display_title(&target_title)
            } else {
                saved_tree_node_title(
                    &self.connection_store,
                    &snapshot.origin,
                    &snapshot.username,
                    &snapshot.host,
                )
            };
            self.ssh_nodes.insert(
                node_id.clone(),
                WorkspaceSshNode {
                    saved_connection_id: snapshot.origin.saved_connection_id().map(str::to_string),
                    endpoint: WorkspaceSshNodeEndpoint {
                        host: snapshot.host,
                        port: snapshot.port,
                        username: snapshot.username,
                    },
                    title,
                    terminal_options: ConnectionTerminalOptions::default(),
                    dedicated_new_terminal_connection: false,
                    ssh_channel_strategy: SshChannelStrategy::default(),
                    terminal_ids: Vec::new(),
                    readiness: NodeReadiness::Disconnected,
                    pending_auth_save_target: None,
                },
            );
        }
        if let Some(saved_connection_id) = index_saved_target {
            self.saved_ssh_nodes.insert(
                saved_connection_id.to_string(),
                expansion.target_node_id.clone(),
            );
        }
    }

    pub(in crate::workspace) fn allow_discovery_channel_request(
        &mut self,
        node_id: &NodeId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(origin) = self.node_router.runtime_store().discovery_origin(node_id) else {
            return true;
        };
        if origin.allows_asset_channels() {
            return true;
        }
        if self
            .discovery
            .can_open(&origin.source_id, &origin.target_id)
        {
            self.prompt_reopen_discovery_target(node_id, window, cx);
        } else {
            self.report_discovery_open_failure(
                oxideterm_discovery::DiscoveryFailure::StaleTarget,
                cx,
            );
        }
        false
    }

    pub(in crate::workspace) fn ssh_terminal_session_config(
        &mut self,
        node_id: &NodeId,
        session_id: TerminalSessionId,
        reuse_connection_id: Option<String>,
        post_connect_command: Option<String>,
        allow_dedicated_connection: bool,
        cx: &mut Context<Self>,
    ) -> Result<SshSessionConfig> {
        self.ssh_terminal_session_config_with_directory(
            node_id,
            session_id,
            reuse_connection_id,
            post_connect_command,
            None,
            allow_dedicated_connection,
            cx,
        )
    }

    fn ssh_terminal_session_config_with_directory(
        &mut self,
        node_id: &NodeId,
        session_id: TerminalSessionId,
        reuse_connection_id: Option<String>,
        post_connect_command: Option<String>,
        working_directory_override: Option<String>,
        allow_dedicated_connection: bool,
        cx: &mut Context<Self>,
    ) -> Result<SshSessionConfig> {
        let (
            host,
            port,
            username,
            saved_connection_id,
            node_dedicated_new_terminal_connection,
            node_ssh_channel_strategy,
        ) = self
            .ssh_nodes
            .get(node_id)
            .map(|node| {
                (
                    node.endpoint.host.clone(),
                    node.endpoint.port,
                    node.endpoint.username.clone(),
                    node.saved_connection_id.clone(),
                    node.dedicated_new_terminal_connection,
                    node.ssh_channel_strategy,
                )
            })
            .ok_or_else(|| anyhow::anyhow!("SSH node {} not found", node_id.0))?;
        let saved_connection_policy = saved_connection_id
            .as_deref()
            .and_then(|id| self.connection_store.get(id))
            .map(|connection| {
                (
                    connection.options.dedicated_new_terminal_connection,
                    connection.options.ssh_channel_strategy,
                )
            });
        let discovery_origin = self.node_router.runtime_store().discovery_origin(node_id);
        let dedicated_new_terminal_connection = discovery_origin.is_none()
            && reuse_connection_id.is_none()
            && should_use_dedicated_terminal_connection(
                allow_dedicated_connection,
                saved_connection_policy.map(|policy| policy.0),
                node_dedicated_new_terminal_connection,
                saved_connection_policy
                    .map(|policy| policy.1)
                    .unwrap_or(node_ssh_channel_strategy),
            );
        let connection_id = reuse_connection_id
            .or_else(|| self.node_router.connection_id_for_node(node_id))
            .ok_or_else(|| anyhow::anyhow!("SSH node {} is not connected", node_id.0))?;
        if !self.node_router.contains_node(node_id) {
            return Err(anyhow::anyhow!(
                "SSH node {} has no runtime owner",
                node_id.0
            ));
        }
        let node_x11_forwarding = self
            .node_router
            .node_x11_forwarding(node_id)
            .map_err(|error| anyhow::anyhow!(error.to_string()))?;

        let preference_overrides = self.terminal_preference_overrides_for_ssh_node(node_id);
        let mut preferences =
            self.prepare_terminal_preferences_for_tab_kind(&TabKind::SshTerminal, cx);
        // Saved connections retain history across node recreation; temporary nodes stay isolated.
        preferences.command_history = self.ssh_command_history(node_id).unwrap_or_default();
        self.ssh_terminal_command_histories
            .insert(node_id.clone(), preferences.command_history.clone());
        preference_overrides.apply_to(&mut preferences);
        let consumer = ConnectionConsumer::Terminal(session_id.0.to_string());
        let admission = if allow_dedicated_connection && discovery_origin.is_some() {
            self.ssh_registry.admit_terminal(&connection_id)
        } else {
            self.ssh_registry.admit_initial_terminal(&connection_id)
        }
        .ok_or_else(|| anyhow::anyhow!(self.i18n.t("settings_view.discovery.stale_target")))?;
        let session_config = if dedicated_new_terminal_connection {
            // This zeroizing, secret-bearing snapshot moves directly into the
            // terminal task and is never copied into WorkspaceSshNode UI state.
            let runtime_snapshot = self
                .node_router
                .node_runtime_snapshot(node_id)
                .ok_or_else(|| anyhow::anyhow!("SSH node {} has no runtime config", node_id.0))?;
            let parent_connection_id = runtime_snapshot
                .parent_id
                .map(|parent_id| {
                    self.node_router
                        .connection_id_for_node(&parent_id)
                        .ok_or_else(|| {
                            anyhow::anyhow!("SSH parent node {} is not connected", parent_id.0)
                        })
                })
                .transpose()?;
            let prompt_handler = self.workspace_runtime.read(cx).native_ssh_prompt_handler();
            let prompt_handler =
                Arc::new(prompt_handler.as_ref().clone().for_node(node_id.clone()));
            SshSessionConfig::for_dedicated_connection(
                runtime_snapshot.config,
                parent_connection_id,
            )
            .with_prompt_handler(prompt_handler)
            .with_managed_key_resolver(managed_key_resolver_from_store(&self.connection_store))
            .with_registry(self.ssh_registry.clone(), consumer)
        } else {
            // The default path adds a channel to the node-owned transport and
            // never clones its authentication configuration.
            SshSessionConfig::for_existing_connection(connection_id.clone(), host, port, username)
                .with_x11_forwarding_override(node_x11_forwarding)
                .with_registry(self.ssh_registry.clone(), consumer)
        }
        .with_terminal_route(connection_id, Some(admission))
        .with_post_connect_command(post_connect_command)
        .with_default_project_directory(
            working_directory_override
                .filter(|dir| !dir.trim().is_empty())
                .or_else(|| self.ssh_node_default_project_directory(node_id)),
        )
        // Both policies keep remounted tabs on the deferred PTY boundary
        // so authentication cannot briefly start at a fallback size.
        .with_deferred_pty(true)
        .with_runtime(self.forwarding_runtime.clone())
        .with_trzsz_policy(preferences.trzsz_policy.clone());
        Ok(session_config)
    }

    pub(in crate::workspace) fn create_ssh_terminal_pane_for_existing_node(
        &mut self,
        node_id: &NodeId,
        post_connect_command: Option<String>,
        allow_dedicated_connection: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(PaneId, TerminalSessionId)> {
        self.create_ssh_terminal_pane_for_existing_node_with_directory(
            node_id,
            post_connect_command,
            None,
            allow_dedicated_connection,
            window,
            cx,
        )
    }

    fn create_ssh_terminal_pane_for_existing_node_with_directory(
        &mut self,
        node_id: &NodeId,
        post_connect_command: Option<String>,
        working_directory_override: Option<String>,
        allow_dedicated_connection: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(PaneId, TerminalSessionId)> {
        if allow_dedicated_connection && !self.allow_discovery_channel_request(node_id, window, cx)
        {
            anyhow::bail!(self.i18n.t("settings_view.discovery.reopen"));
        }
        let pane_id = self.alloc_pane_id(cx);
        let session_id = self.alloc_session_id(cx);
        let session_config = self.ssh_terminal_session_config_with_directory(
            node_id,
            session_id,
            None,
            post_connect_command,
            working_directory_override,
            allow_dedicated_connection,
            cx,
        )?;
        let preference_overrides = self.terminal_preference_overrides_for_ssh_node(node_id);
        let mut preferences =
            self.prepare_terminal_preferences_for_tab_kind(&TabKind::SshTerminal, cx);
        preferences.command_history = self.ssh_command_history(node_id).unwrap_or_default();
        self.ssh_terminal_command_histories
            .insert(node_id.clone(), preferences.command_history.clone());
        preference_overrides.apply_to(&mut preferences);
        self.register_existing_ssh_terminal_session(node_id, session_id, cx)?;
        let shared_session = TerminalPane::ssh_shared_session(session_config, &preferences);
        self.register_terminal_endpoint_session(node_id, session_id, shared_session.clone(), cx);
        let pane = cx.new(|cx| {
            TerminalPane::from_shared_session(shared_session, preferences, window, cx)
                .expect("failed to remount ssh terminal pane")
                .with_preference_overrides(preference_overrides)
        });
        self.register_terminal_pane(pane_id, session_id, pane, window, cx);
        if let Some(saved_connection_id) = self
            .ssh_nodes
            .get(node_id)
            .and_then(|node| node.saved_connection_id.clone())
        {
            self.register_terminal_saved_connection(
                session_id,
                oxideterm_terminal_triggers::SavedConnectionKind::Ssh,
                saved_connection_id,
                cx,
            );
        }
        self.refresh_native_plugin_terminal_hooks(cx);
        self.persist_session_tree_snapshot();
        Ok((pane_id, session_id))
    }

    pub(in crate::workspace) fn create_ssh_terminal_tab_for_existing_node(
        &mut self,
        node_id: &NodeId,
        post_connect_command: Option<String>,
        title: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        self.create_ssh_terminal_tab_for_existing_node_with_policy(
            node_id,
            post_connect_command,
            title,
            true,
            window,
            cx,
        )
    }

    fn create_initial_ssh_terminal_tab_for_existing_node(
        &mut self,
        launch_origin: TerminalLaunchOrigin,
        node_id: &NodeId,
        post_connect_command: Option<String>,
        title: String,
        open_sftp_on_connect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let origin = self.node_router.runtime_store().discovery_origin(node_id);
        // Revocation removes the public operation before an already queued UI result can arrive.
        if origin.as_ref().is_some_and(|origin| !origin.usable()) {
            anyhow::bail!("The discovery open is no longer authorized");
        }
        let mcp = origin
            .as_ref()
            .and_then(|origin| {
                self.public_mcp
                    .discovery_open_for_instance(&origin.instance_id)
            })
            .filter(|op| op.session().is_none());
        if mcp
            .as_ref()
            .is_some_and(|op| op.is_finished() || !op.target.is_current())
        {
            anyhow::bail!("The discovery open is no longer authorized");
        }
        let session_id = self
            .create_ssh_terminal_tab_for_existing_node_with_policy(
                node_id,
                post_connect_command,
                title,
                false,
                window,
                cx,
            )
            .inspect_err(|_| {
                if let Some(op) = &mcp {
                    op.fail("The discovery SSH terminal could not be created");
                }
                if let Some(origin) = self.node_router.runtime_store().discovery_origin(node_id) {
                    origin.finish_open_request();
                }
            })?;
        if let Some(op) = mcp {
            self.bind_public_discovery_terminal(&op, session_id, cx);
            return Ok(session_id);
        } else if launch_origin == TerminalLaunchOrigin::Manual {
            self.mark_manual_terminal_created(session_id, cx);
        }
        self.maybe_open_sftp_after_terminal_open(
            node_id,
            session_id,
            open_sftp_on_connect,
            window,
            cx,
        );
        Ok(session_id)
    }

    /// Open SFTP for a freshly-created terminal when requested, then restore the
    /// terminal tab so the user keeps typing where the connection started.
    pub(in crate::workspace) fn maybe_open_sftp_after_terminal_open(
        &mut self,
        node_id: &NodeId,
        session_id: TerminalSessionId,
        open_sftp_on_connect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !open_sftp_on_connect || !self.node_allows_sftp(node_id) {
            return;
        }
        let terminal_tab_id = self
            .tab_host
            .read(cx)
            .terminal_location(session_id)
            .map(|location| location.tab_id);
        self.open_sftp_tab(node_id.clone(), window, cx);
        if let Some(tab_id) = terminal_tab_id
            && !self.tab_host.read(cx).is_outside_main_window(tab_id)
        {
            self.set_main_window_active_tab(Some(tab_id), cx);
            self.focus_active_pane(window, cx);
        }
    }

    fn create_ssh_terminal_tab_for_existing_node_in_group(
        &mut self,
        node_id: &NodeId,
        post_connect_command: Option<String>,
        working_directory_override: Option<String>,
        title: String,
        group: Option<bool>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        self.create_ssh_terminal_tab_for_existing_node_with_options(
            node_id,
            post_connect_command,
            working_directory_override,
            title,
            group,
            true,
            window,
            cx,
        )
    }

    fn create_ssh_terminal_tab_for_existing_node_with_policy(
        &mut self,
        node_id: &NodeId,
        post_connect_command: Option<String>,
        title: String,
        allow_dedicated_connection: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        self.create_ssh_terminal_tab_for_existing_node_with_options(
            node_id,
            post_connect_command,
            None,
            title,
            None,
            allow_dedicated_connection,
            window,
            cx,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn create_ssh_terminal_tab_for_existing_node_with_options(
        &mut self,
        node_id: &NodeId,
        post_connect_command: Option<String>,
        working_directory_override: Option<String>,
        title: String,
        group: Option<bool>,
        allow_dedicated_connection: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<TerminalSessionId> {
        let tab_id = self.alloc_tab_id(cx);
        let (pane_id, session_id) = self
            .create_ssh_terminal_pane_for_existing_node_with_directory(
                node_id,
                post_connect_command,
                working_directory_override,
                allow_dedicated_connection,
                window,
                cx,
            )?;
        self.insert_tab_in_group(
            Tab {
                id: tab_id,
                kind: TabKind::SshTerminal,
                title,
                title_source: TabTitleSource::Static,
                root_pane: Some(PaneNode::leaf(pane_id, session_id)),
                active_pane_id: Some(pane_id),
            },
            group,
            cx,
        );
        self.bind_terminal_location(tab_id, pane_id, session_id, cx);
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Terminal;
        // Creation bypasses sync_active_tab_surface, so node ownership must be
        // re-derived here; otherwise a previously highlighted host row stays
        // lit after the new terminal tab takes over.
        self.sync_active_ssh_node_from_terminal_session(cx);
        self.needs_active_pane_focus = true;
        self.focus_active_pane(window, cx);
        self.reveal_active_tab(window, cx);
        self.persist_session_tree_snapshot();
        // The node remains the route owner even when the new tab has a
        // dedicated physical connection.
        self.start_remote_shell_integration_terminal_gate(node_id.clone(), false, cx);
        cx.notify();
        Ok(session_id)
    }

    pub(in crate::workspace) fn queue_ssh_terminal_tab_for_existing_node(
        &mut self,
        node_id: NodeId,
        post_connect_command: Option<String>,
        title: String,
        open_sftp_on_connect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if !self.node_is_ready_for_terminal(&node_id) {
            return Err(anyhow::anyhow!("SSH node {} is not ready", node_id.0));
        }
        let open_sftp_on_connect = self.resolve_open_sftp_on_connect(
            self.ssh_nodes
                .get(&node_id)
                .and_then(|node| node.saved_connection_id.as_deref()),
            open_sftp_on_connect,
        );
        let session_id = self.create_ssh_terminal_tab_for_existing_node(
            &node_id,
            post_connect_command,
            title,
            window,
            cx,
        )?;
        self.mark_manual_terminal_created(session_id, cx);
        self.maybe_open_sftp_after_terminal_open(
            &node_id,
            session_id,
            open_sftp_on_connect,
            window,
            cx,
        );
        Ok(())
    }

    fn save_connection_after_terminal_open(
        &mut self,
        request: SaveConnectionWithSftpPolicy,
        cx: &mut Context<Self>,
    ) {
        // Tauri opens the terminal first and treats save failures as a toast,
        // not as a failed SSH connection attempt.
        if let Err(error) = self.connection_store.upsert(request) {
            self.push_command_palette_toast(
                self.i18n.t("modals.new_connection.save_failed"),
                Some(error.to_string()),
                TerminalNoticeVariant::Error,
                cx,
            );
            cx.notify();
            return;
        }
        self.queue_cloud_sync_dirty_refresh(cx);
    }

    pub(in crate::workspace) fn queue_ssh_terminal_tab_for_node_with_mark_used(
        &mut self,
        origin: TerminalLaunchOrigin,
        node_id: NodeId,
        preflight: SshOpenPreflight<'_>,
        post_connect_command: Option<String>,
        config: SshConfig,
        title: String,
        saved_connection_id: Option<String>,
        mark_used_connection_id: Option<String>,
        mut save_after_open: Option<SaveConnectionWithSftpPolicy>,
        open_sftp_on_connect: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.ssh_nodes.entry(node_id.clone()).or_insert_with(|| {
            WorkspaceSshNode::new(
                saved_connection_id.clone(),
                &config,
                title.clone(),
                Vec::new(),
                NodeReadiness::Disconnected,
            )
        });
        if let Some(saved_connection_id) = saved_connection_id.as_deref() {
            self.associate_existing_node_with_saved_connection(&node_id, saved_connection_id);
            self.sync_saved_ssh_tools(cx);
        }
        // An explicit "new terminal" on a saved node still needs a fresh shell.
        let existing = mark_used_connection_id
            .as_ref()
            .and_then(|_| self.saved_terminal_for_node(&node_id, cx))
            .filter(|(session, _)| self.focus_terminal_session(*session, window, cx));
        if self.node_is_ready_for_terminal(&node_id) {
            if let Some((session, _)) = existing {
                if !self.ensure_ssh_terminal_session_running(&node_id, session, cx) {
                    return Ok(());
                }
                self.maybe_open_sftp_after_terminal_open(
                    &node_id,
                    session,
                    open_sftp_on_connect,
                    window,
                    cx,
                );
            } else {
                self.create_initial_ssh_terminal_tab_for_existing_node(
                    origin,
                    &node_id,
                    post_connect_command,
                    title,
                    open_sftp_on_connect,
                    window,
                    cx,
                )?;
            }
            if let Some(request) = save_after_open {
                self.save_connection_after_terminal_open(request, cx);
            }
            if let Some(connection_id) = mark_used_connection_id.as_deref() {
                self.mark_saved_connection_used_for_node(&node_id, connection_id);
            }
            return Ok(());
        }
        let target_has_parent = self
            .node_router
            .node_metadata(&node_id)
            .and_then(|snapshot| snapshot.parent_id)
            .is_some();
        let (needs_tree_check, preflight) = match preflight {
            SshOpenPreflight::SessionTree => (
                !self
                    .workspace_runtime
                    .read(cx)
                    .node_has_in_flight_connection(&node_id)
                    && !self.node_connection_is_active_or_connecting(&node_id),
                None,
            ),
            SshOpenPreflight::Verified(attempt) => (
                target_has_parent && self.node_router.connection_id_for_node(&node_id).is_none(),
                attempt,
            ),
        };
        if needs_tree_check {
            // A manual root open requests a new shell, not a focus/reopen of
            // an existing saved terminal when the preflight completes.
            let intent = mark_used_connection_id
                .clone()
                .or_else(|| saved_connection_id.filter(|_| target_has_parent))
                .map(|id| SshConnectionIntent::ConnectSaved {
                    preflight_attempt_id: None,
                    origin,
                    id,
                    auth_save_target: None,
                    open_sftp_on_connect,
                })
                .unwrap_or_else(|| {
                    let terminal_options = self
                        .ssh_nodes
                        .get(&node_id)
                        .map(|node| node.terminal_options.clone())
                        .unwrap_or_default();
                    SshConnectionIntent::Connect(SshTerminalConnectionOptions {
                        preflight_attempt_id: None,
                        ssh_tools: self.node_ssh_tools(&node_id),
                        origin,
                        terminal: terminal_options,
                        dedicated_new_terminal_connection: self
                            .ssh_nodes
                            .get(&node_id)
                            .is_some_and(|node| node.dedicated_new_terminal_connection),
                        sftp_on_connect_policy: if open_sftp_on_connect {
                            oxideterm_connections::ConnectionSftpOnConnectPolicy::Enabled
                        } else {
                            oxideterm_connections::ConnectionSftpOnConnectPolicy::Disabled
                        },
                        ssh_channel_strategy: self
                            .ssh_nodes
                            .get(&node_id)
                            .map(|node| node.ssh_channel_strategy)
                            .unwrap_or_default(),
                    })
                });
            if self.start_existing_session_tree_connect(
                node_id.clone(),
                title.clone(),
                intent,
                &mut save_after_open,
                window,
                cx,
            ) {
                cx.notify();
                return Ok(());
            }
        }
        let queue_outcome = self.workspace_runtime.update(cx, |runtime, runtime_cx| {
            runtime.queue_ssh_terminal_open(
                runtime_entity::PendingSshTerminalOpen {
                    origin,
                    reconnect_session_id: existing.as_ref().map(|(session, _)| *session),
                    node_id: node_id.clone(),
                    post_connect_command,
                    mark_used_connection_id,
                    save_after_open,
                    cleanup_node_id: None,
                    title,
                    open_sftp_on_connect,
                },
                runtime_cx,
            )
        });
        if queue_outcome == runtime_entity::QueueSshTerminalOpenOutcome::WorkspaceShuttingDown {
            return Err(anyhow::anyhow!("workspace runtime is shutting down"));
        }
        if queue_outcome == runtime_entity::QueueSshTerminalOpenOutcome::Ready {
            cx.notify();
            return Ok(());
        }
        if let Some((_, pane)) = &existing
            && pane.read(cx).can_reconnect_ssh()
        {
            pane.update(cx, |pane, cx| pane.set_ssh_reconnect_pending(true, cx));
        }
        if !self
            .workspace_runtime
            .read(cx)
            .node_has_in_flight_connection(&node_id)
            && !self.ensure_node_connection_started_for_open(&node_id, preflight, cx)
        {
            if let Some((session, pane)) = existing {
                self.workspace_runtime.update(cx, |runtime, _| {
                    runtime.remove_pending_ssh_terminal_reconnect(&node_id, session);
                });
                pane.update(cx, |pane, cx| pane.clear_ssh_reconnect_waiting(cx));
            }
            if let Some(node) = self.ssh_nodes.get_mut(&node_id) {
                node.pending_auth_save_target = None;
            }
        }
        cx.notify();
        Ok(())
    }

    fn ensure_ssh_terminal_session_running(
        &mut self,
        node_id: &NodeId,
        session: TerminalSessionId,
        cx: &mut Context<Self>,
    ) -> bool {
        // Automatic recovery can restore this exact pane before a queued open arrives.
        let Some(pane) = self.terminal_pane_for_session(session, cx) else {
            return false;
        };
        pane.read(cx).ssh_reconnect_starting()
            || pane.read(cx).lifecycle().is_running()
            || self.reconnect_ssh_terminal_session(session, node_id, false, cx)
    }

    pub(in crate::workspace) fn open_ready_ssh_terminal_requests(
        &mut self,
        requests: Vec<runtime_entity::PendingSshTerminalOpen>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let mut opened = false;
        for request in requests {
            if let Some(session_id) = request.reconnect_session_id {
                if !self.ensure_ssh_terminal_session_running(&request.node_id, session_id, cx) {
                    continue;
                }
                self.maybe_open_sftp_after_terminal_open(
                    &request.node_id,
                    session_id,
                    request.open_sftp_on_connect,
                    window,
                    cx,
                );
            } else if let Err(error) = self.create_initial_ssh_terminal_tab_for_existing_node(
                request.origin,
                &request.node_id,
                request.post_connect_command,
                request.title,
                request.open_sftp_on_connect,
                window,
                cx,
            ) {
                if self
                    .node_router
                    .runtime_store()
                    .discovery_origin(&request.node_id)
                    .is_some()
                {
                    self.report_discovery_open_error(error.to_string(), cx);
                }
                continue;
            }
            if let Some(save_request) = request.save_after_open {
                self.save_connection_after_terminal_open(save_request, cx);
            }
            if let Some(connection_id) = request.mark_used_connection_id.as_deref() {
                self.mark_saved_connection_used_for_node(&request.node_id, connection_id);
            }
            opened = true;
        }
        opened
    }

    pub(in crate::workspace) fn node_is_ready_for_terminal(&self, node_id: &NodeId) -> bool {
        self.node_router
            .node_state(node_id)
            .is_ok_and(|snapshot| snapshot.state.readiness == NodeReadiness::Ready)
    }

    pub(in crate::workspace) fn register_terminal_endpoint_session(
        &mut self,
        node_id: &NodeId,
        session_id: TerminalSessionId,
        session: SharedTerminalSession,
        cx: &mut Context<Self>,
    ) {
        let endpoint = TerminalEndpoint {
            // Native GPUI does not need a loopback WebSocket, but the owner
            // boundary mirrors Tauri: NodeRouter exposes a stable terminal
            // endpoint and GPUI panes consume the session by id instead of
            // being the authoritative terminal owner.
            ws_port: 0,
            ws_token: zeroize::Zeroizing::new(format!("native-terminal-{}", session_id.0)),
            session_id: session_id.0.to_string(),
        };
        let retained = self.workspace_runtime.update(cx, |runtime, _cx| {
            runtime.retain_terminal_endpoint_session(session_id, session)
        });
        debug_assert!(
            retained,
            "registered SSH terminal must retain its endpoint session"
        );
        // Register every endpoint. NodeRouter keeps the first endpoint primary
        // and can elect another live endpoint when that terminal closes.
        self.workspace_runtime
            .read(cx)
            .bind_ssh_terminal_endpoint(node_id, endpoint);
        self.persist_session_tree_snapshot();
    }

    pub(in crate::workspace) fn open_settings_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(target_os = "windows")]
        self.ensure_wsl_shells(cx);
        let tab_id = if let Some(tab) = self
            .tabs(cx)
            .iter()
            .find(|tab| tab.kind == TabKind::Settings)
        {
            tab.id
        } else {
            let tab_id = self.alloc_tab_id(cx);
            self.insert_tab(
                Tab {
                    id: tab_id,
                    kind: TabKind::Settings,
                    title: self.i18n.t("settings_view.title"),
                    title_source: TabTitleSource::I18nKey("settings_view.title"),
                    root_pane: None,
                    active_pane_id: None,
                },
                cx,
            );
            tab_id
        };
        if self.focus_detached_tab_window(tab_id, cx) {
            return;
        }
        self.set_main_window_active_tab(Some(tab_id), cx);
        self.active_surface = ActiveSurface::Settings;
        self.needs_active_pane_focus = false;
        // Opening Settings must preserve the user's current primary-sidebar state.
        self.reveal_active_tab(window, cx);
        if self.settings_workspace.read(cx).route_snapshot().active_tab == SettingsTab::General {
            self.refresh_cli_companion_status(cx);
            #[cfg(not(target_os = "macos"))]
            self.refresh_launch_at_login_status(cx);
        }
        cx.notify();
    }
}

fn ssh_config_from_proxy_hop(hop: ProxyHopConfig, target: &SshConfig) -> SshConfig {
    let ProxyHopConfig {
        totp,
        host,
        port,
        username,
        auth,
        agent_forwarding,
        identity_agent,
        agent_forwarding_socket,
        legacy_ssh_compatibility,
        ssh_algorithms,
        strict_host_key_checking,
        trust_host_key,
        expected_host_key_fingerprint,
    } = hop;
    SshConfig {
        totp,
        host,
        port,
        username,
        auth,
        timeout_secs: target.timeout_secs,
        upstream_proxy: target.upstream_proxy.clone(),
        proxy_chain: None,
        agent_forwarding,
        identity_agent,
        agent_forwarding_socket,
        legacy_ssh_compatibility,
        ssh_algorithms,
        strict_host_key_checking,
        trust_host_key,
        expected_host_key_fingerprint,
        ..SshConfig::default()
    }
}

#[cfg(test)]
mod create_tests {
    use super::*;

    #[test]
    fn ssh_root_node_allocator_skips_restored_node_ids() {
        let occupied_node_ids = HashSet::from([
            NodeId::new("ssh-1"),
            NodeId::new("ssh-2"),
            NodeId::new("direct-restored"),
        ]);
        let mut next_sequence = 1;

        let node_id = next_available_ssh_root_node_id(&mut next_sequence, |node_id| {
            occupied_node_ids.contains(node_id)
        });

        assert_eq!(node_id, NodeId::new("ssh-3"));
        assert_eq!(next_sequence, 4);
    }

    fn saved_connection_metadata(id: &str) -> oxideterm_connections::SavedConnection {
        // This fixture deliberately has no runtime credential so reuse can be
        // verified against persisted route identity alone.
        serde_json::from_value(serde_json::json!({
            "id": id,
            "name": "Saved connection",
            "host": "shared.example.com",
            "port": 22,
            "username": "ops",
            "auth": { "type": "password" },
            "created_at": "2026-01-01T00:00:00Z"
        }))
        .expect("valid saved connection fixture")
    }

    #[test]
    fn proxy_hop_conversion_moves_auth_and_preserves_transport_options() {
        let connect_timeout_seconds = 180;
        let config = ssh_config_from_proxy_hop(
            ProxyHopConfig {
                totp: None,
                host: "jump.example.com".to_string(),
                port: 2202,
                username: "operator".to_string(),
                auth: AuthMethod::password("runtime-secret"),
                agent_forwarding: true,
                identity_agent: Some("/tmp/identity-agent.sock".to_string()),
                agent_forwarding_socket: Some("/tmp/forward-agent.sock".to_string()),
                legacy_ssh_compatibility: true,
                ssh_algorithms: oxideterm_connections::SshAlgorithmPreferences::default(),
                strict_host_key_checking: true,
                trust_host_key: Some(false),
                expected_host_key_fingerprint: Some("SHA256:test".to_string()),
            },
            &SshConfig {
                timeout_secs: connect_timeout_seconds,
                ..SshConfig::default()
            },
        );

        assert_eq!(config.host, "jump.example.com");
        assert_eq!(config.port, 2202);
        assert_eq!(config.username, "operator");
        assert_eq!(config.timeout_secs, connect_timeout_seconds);
        assert!(config.agent_forwarding);
        assert_eq!(
            config.identity_agent.as_deref(),
            Some("/tmp/identity-agent.sock")
        );
        assert_eq!(
            config.agent_forwarding_socket.as_deref(),
            Some("/tmp/forward-agent.sock")
        );
        assert!(config.legacy_ssh_compatibility);
        assert!(config.strict_host_key_checking);
        assert_eq!(config.trust_host_key, Some(false));
        assert_eq!(
            config.expected_host_key_fingerprint.as_deref(),
            Some("SHA256:test")
        );
        match config.auth {
            AuthMethod::Password { password, .. } => {
                assert_eq!(password.as_str(), "runtime-secret");
            }
            _ => panic!("proxy hop password authentication was not preserved"),
        }
    }

    #[test]
    fn dedicated_policy_applies_only_to_explicit_additional_terminals() {
        assert!(!should_use_dedicated_terminal_connection(
            false,
            Some(true),
            true,
            SshChannelStrategy::DedicatedPerConsumer,
        ));
        assert!(should_use_dedicated_terminal_connection(
            true,
            Some(true),
            false,
            SshChannelStrategy::Multiplexed,
        ));
        assert!(should_use_dedicated_terminal_connection(
            true,
            None,
            true,
            SshChannelStrategy::Multiplexed,
        ));
        assert!(!should_use_dedicated_terminal_connection(
            true,
            Some(false),
            true,
            SshChannelStrategy::Multiplexed,
        ));
        assert!(should_use_dedicated_terminal_connection(
            true,
            Some(false),
            false,
            SshChannelStrategy::DedicatedPerConsumer,
        ));
    }

    #[test]
    fn reused_ssh_node_accepts_a_saved_owner_without_replacing_it() {
        let mut node = WorkspaceSshNode::new(
            None,
            &SshConfig::default(),
            "lipsc@100.118.61.75".to_string(),
            vec![TerminalSessionId(1)],
            NodeReadiness::Ready,
        );

        assert!(attach_saved_owner_to_reused_ssh_node(&mut node, "home-100"));
        assert_eq!(node.saved_connection_id.as_deref(), Some("home-100"));
        assert!(!attach_saved_owner_to_reused_ssh_node(
            &mut node,
            "other-owner"
        ));
        assert_eq!(node.saved_connection_id.as_deref(), Some("home-100"));
    }

    #[test]
    fn saved_node_reconnect_uses_credentials_entered_after_restore() {
        for accept_new_host_key in [false, true] {
            let router =
                NodeRouter::new(SshConnectionRegistry::new(ConnectionPoolConfig::default()));
            let node_id = NodeId::new("restored-node");
            let restored = SshConfig {
                auth: AuthMethod::password_prompt(),
                ..SshConfig::password("target.example.com", 22, "ops", "")
            };
            router.upsert_node_with_origin(
                node_id.clone(),
                restored,
                NodeOrigin::Restored {
                    saved_connection_id: "saved-a".to_string(),
                },
            );
            let mut entered =
                SshConfig::password("target.example.com", 22, "ops", "entered-test-secret");
            if accept_new_host_key {
                entered.strict_host_key_checking = true;
                entered.trust_host_key = Some(true);
                entered.expected_host_key_fingerprint =
                    Some("SHA256:accepted-test-key".to_string());
            }
            assert!(saved_node_route_matches_config(&router, &node_id, &entered));
            let launched =
                updated_saved_node_config_for_connect(&router, &node_id, &entered).unwrap();
            assert_eq!(
                launched.expected_host_key_fingerprint.as_deref(),
                accept_new_host_key.then_some("SHA256:accepted-test-key")
            );
            assert_eq!(
                launched.auth,
                AuthMethod::password("entered-test-secret"),
                "the first transport must receive the entered password: accept_new_host_key={accept_new_host_key}",
            );
            let owner = router.node_runtime_snapshot(&node_id).unwrap();
            assert_eq!(
                owner.config.auth,
                AuthMethod::password("entered-test-secret")
            );
            assert_eq!(owner.origin.saved_connection_id(), Some("saved-a"));
        }
    }

    #[test]
    fn saved_node_in_use_retains_its_current_authentication_owner() {
        for state in [ConnectionState::Active, ConnectionState::Connecting] {
            let registry = SshConnectionRegistry::new(ConnectionPoolConfig::default());
            let router = NodeRouter::new(registry.clone());
            let node_id = NodeId::new("shared-node");
            let current =
                SshConfig::password("target.example.com", 22, "ops", "active-test-secret");
            let handle = registry.acquire(
                current.clone(),
                ConnectionConsumer::NodeRouter(node_id.0.clone()),
            );
            let physical = Arc::new(());
            handle.set_physical(physical.clone());
            registry.mark_state(handle.connection_id(), state).unwrap();
            router.upsert_node_with_origin(
                node_id.clone(),
                current,
                NodeOrigin::Restored {
                    saved_connection_id: "saved-a".to_string(),
                },
            );
            router
                .bind_connection(&node_id, handle.connection_id().to_string())
                .unwrap();
            let entered =
                SshConfig::password("target.example.com", 22, "ops", "entered-test-secret");
            let config =
                updated_saved_node_config_for_connect(&router, &node_id, &entered).unwrap();
            assert_eq!(config.auth, AuthMethod::password("active-test-secret"));
            assert_eq!(
                router.node_runtime_snapshot(&node_id).unwrap().config.auth,
                AuthMethod::password("active-test-secret")
            );
            assert!(Arc::ptr_eq(&handle.physical::<()>().unwrap(), &physical));
        }
    }

    #[test]
    fn restored_saved_proxy_route_preserves_hop_names_and_reuse_identity() {
        let directory = tempfile::tempdir().unwrap();
        let mut store =
            oxideterm_connections::ConnectionStore::load(directory.path().join("connections.json"))
                .unwrap();
        let mut jump = saved_connection_metadata("jump");
        jump.name = "Saved\tjump".into();
        jump.host = "jump.example.com".into();
        jump.auth = oxideterm_connections::SavedAuth::Agent;
        store.upsert_imported_connection(jump).unwrap();
        let mut target = saved_connection_metadata("destination");
        target.name = "Saved\tdestination".into();
        target.auth = oxideterm_connections::SavedAuth::Agent;
        target.options.jump_host = Some("jump".into());
        target.upstream_proxy = SavedUpstreamProxyPolicy::Custom {
            proxy: oxideterm_connections::SavedUpstreamProxyConfig {
                protocol: oxideterm_connections::SavedUpstreamProxyProtocol::Socks5,
                host: "proxy.example.com".into(),
                port: 1080,
                auth: oxideterm_connections::SavedUpstreamProxyAuth::None,
                remote_dns: true,
                no_proxy: String::new(),
            },
        };
        store.upsert_imported_connection(target.clone()).unwrap();
        let settings = PersistedSettings::default();
        let requested =
            oxideterm_session_adapter::ssh_config_from_saved_connection(&store, &settings, &target)
                .unwrap();
        let mut config = requested.clone();
        let hops = config
            .proxy_chain
            .take()
            .unwrap()
            .into_iter()
            .map(|hop| ssh_config_from_proxy_hop(hop, &config))
            .collect();
        let router = NodeRouter::new(SshConnectionRegistry::new(ConnectionPoolConfig::default()));
        let route = router
            .expand_manual_preset("destination", hops, config)
            .unwrap();
        let titles = |router: &NodeRouter| {
            route
                .path_node_ids
                .iter()
                .map(|id| {
                    let node = router.node_metadata(id).unwrap();
                    saved_tree_node_title(&store, &node.origin, &node.username, &node.host)
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(titles(&router), ["Saved jump", "Saved destination"]);
        assert_eq!(
            router
                .node_runtime_snapshot(&route.path_node_ids[0])
                .unwrap()
                .config
                .upstream_proxy
                .unwrap()
                .host,
            "proxy.example.com"
        );

        let bytes = serde_json::to_vec(&router.export_persistence_snapshot()).unwrap();
        let persisted: NodeTreePersistenceSnapshot = serde_json::from_slice(&bytes).unwrap();
        let mut snapshot = router.export_tree_snapshot();
        for node in &mut snapshot.nodes {
            let saved = persisted
                .nodes
                .iter()
                .find(|saved| saved.id == node.id)
                .unwrap();
            assert!(saved.config.is_none());
            // Pre-role snapshots carry only the saved id and hop index.
            let mut legacy = serde_json::to_value(&saved.origin).unwrap();
            legacy.as_object_mut().unwrap().remove("is_target");
            node.origin = serde_json::from_value(legacy).unwrap();
            node.config = saved_origin_config(&store, &settings, &mut node.origin).unwrap();
            assert_eq!(
                node.origin.saved_target_id(),
                (node.id == route.target_node_id).then_some("destination")
            );
        }
        let restored = NodeRouter::new(SshConnectionRegistry::new(ConnectionPoolConfig::default()));
        restored.apply_tree_snapshot(snapshot).unwrap();
        assert_eq!(titles(&restored), ["Saved jump", "Saved destination"]);
        assert_eq!(
            restored
                .node_metadata(&route.path_node_ids[0])
                .unwrap()
                .host,
            "jump.example.com"
        );
        assert_eq!(
            restored.path_to_node(&route.target_node_id).unwrap(),
            route.path_node_ids
        );
        let nodes = HashMap::from([(
            route.target_node_id.clone(),
            WorkspaceSshNode::new(
                Some("destination".into()),
                &requested,
                "Saved destination".into(),
                Vec::new(),
                NodeReadiness::Disconnected,
            ),
        )]);
        let index = HashMap::from([("destination".into(), route.target_node_id.clone())]);
        assert_eq!(
            reusable_indexed_saved_node_for_config(
                &index,
                &nodes,
                &restored,
                "destination",
                &requested,
            ),
            Some(route.target_node_id)
        );
    }

    fn attach_failing_ssh_terminal(
        ws: &mut WorkspaceApp,
        node: &NodeId,
        window: &mut Window,
        cx: &mut Context<WorkspaceApp>,
    ) -> TerminalSessionId {
        // The registry binding is ready, but the in-memory transport cannot open a
        // shell channel. This leaves a real exited SSH pane without dialing a host.
        let config = ws.node_router.node_runtime_snapshot(node).unwrap().config;
        let handle = ws
            .ssh_registry
            .acquire(config, ConnectionConsumer::NodeRouter(node.0.clone()));
        handle.set_physical(Arc::new(()));
        ws.ssh_registry
            .mark_state(handle.connection_id(), ConnectionState::Active);
        ws.node_router
            .bind_connection(node, handle.connection_id())
            .unwrap();
        ws.create_ssh_terminal_tab_for_existing_node_with_policy(
            node,
            None,
            "Existing".into(),
            false,
            window,
            cx,
        )
        .unwrap()
    }

    #[gpui::test]
    async fn saved_open_restarts_an_exited_shell_once_and_retries_offline_in_place(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::workspace::session_manager::tests::isolated_workspace_fixture;

        let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_SAVED_REOPEN_DIR") else {
            return;
        };
        cx.executor().allow_parking();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let ws = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(ws, window, cx)
        });
        let ws = shell.read_with(cx, |shell, _| shell.session_entity());
        let saved = saved_connection_metadata("reopen");
        let config = SshConfig {
            host: saved.host.clone(),
            username: saved.username.clone(),
            pre_connect_command: Some("exit 37".into()),
            proxy_command: Some(oxideterm_ssh::ProxyCommandConfig::Unavailable),
            ..Default::default()
        };
        let (node, session, pane, tab) = cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.connection_store
                    .upsert_imported_connection(saved.clone())
                    .unwrap();
                let node = ws.materialize_ssh_root_node(
                    config.clone(),
                    saved.name.clone(),
                    Some(saved.id.clone()),
                );
                let session = attach_failing_ssh_terminal(ws, &node, window, cx);
                let pane = ws.terminal_pane_for_session(session, cx).unwrap();
                (node, session, pane, ws.active_tab_id(cx).unwrap())
            })
        });
        let reopen = |ws: &mut WorkspaceApp,
                      attempt: &str,
                      window: &mut Window,
                      cx: &mut Context<WorkspaceApp>| {
            ws.open_or_create_saved_ssh_terminal_tab(
                saved.id.clone(),
                TerminalLaunchOrigin::Manual,
                config.clone(),
                saved.name.clone(),
                None,
                false,
                Some(attempt),
                window,
                cx,
            )
            .unwrap();
        };
        cx.condition(&pane, |pane, _| pane.can_reconnect_ssh())
            .await;
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.open_settings_tab(window, cx);
                assert!(!ws.try_reuse_active_saved_connection_terminal(
                    &saved.id, &saved, false, window, cx,
                ));
                reopen(ws, "restart", window, cx);
                reopen(ws, "duplicate", window, cx);
                assert_eq!(ws.active_tab_id(cx), Some(tab));
                assert_eq!(pane.read(cx).ssh_reconnect_generation(), 1);
            })
        });
        cx.condition(&pane, |pane, _| pane.can_reconnect_ssh())
            .await;
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.workspace_runtime
                    .update(cx, |runtime, _| runtime.reset_node_connection(&node));
                reopen(ws, "offline", window, cx);
                reopen(ws, "duplicate", window, cx);
                let runtime = ws.workspace_runtime.read(cx);
                assert!(runtime.has_trace_attempt("offline"));
                assert!(!runtime.has_trace_attempt("duplicate"));
                assert!(!pane.read(cx).can_reconnect_ssh());
            })
        });
        cx.condition(&pane, |pane, _| pane.can_reconnect_ssh())
            .await;
        ws.read_with(cx, |ws, cx| {
            let runtime = ws.workspace_runtime.read(cx);
            assert_eq!(runtime.ssh_terminal_session_ids_for_node(&node), [session]);
            assert!(!runtime.node_has_in_flight_connection(&node));
        });
        // Unlike the verified saved-open path above, a sidebar click must
        // stage the root before any transport starts. The failed gate keeps
        // this fixture local even if the worker runs before the assertion.
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                ws.queue_ssh_terminal_tab_for_sidebar_node(node.clone(), window, cx)
                    .unwrap();
                let flow = ws.connections.flow.read(cx);
                let (step, _) = flow.active_proxy_step().expect("direct preflight");
                assert_eq!(step.node_id, node);
                assert!(!step.can_connect_without_preflight());
                assert!(
                    !ws.workspace_runtime
                        .read(cx)
                        .node_has_in_flight_connection(&node)
                );
            })
        });
    }

    fn saved_proxy_destination() -> oxideterm_connections::SavedConnection {
        let mut target = saved_connection_metadata("destination");
        target.upstream_proxy = SavedUpstreamProxyPolicy::Direct;
        target.auth = oxideterm_connections::SavedAuth::Agent;
        target.proxy_chain.push(
            serde_json::from_value(serde_json::json!({
                "saved_connection_id": "jump",
                "host": "jump.example.com",
                "username": "ops",
                "auth": { "type": "agent" }
            }))
            .unwrap(),
        );
        target
    }

    #[gpui::test]
    async fn saved_proxy_open_refreshes_existing_route_without_replacing_consumers(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::workspace::session_manager::tests::isolated_workspace_fixture;

        let Some(_dir) = isolated_workspace_fixture(cx, "OXIDETERM_PROXY_REUSE_DIR") else {
            return;
        };
        cx.executor().allow_parking();
        let (shell, cx) = cx.add_window_view(|window, cx| {
            let ws = cx.new(|cx| WorkspaceApp::new(window, cx, None, None).unwrap());
            WorkspaceWindowShell::new(ws, window, cx)
        });
        let ws = shell.read_with(cx, |shell, _| shell.session_entity());
        cx.update(|window, cx| {
            ws.update(cx, |ws, cx| {
                let target = saved_proxy_destination();
                ws.connection_store
                    .upsert_imported_connection(target.clone())
                    .unwrap();
                let mut requested = oxideterm_session_adapter::ssh_config_from_saved_connection(
                    &ws.connection_store,
                    ws.settings_store.settings(),
                    &target,
                )
                .unwrap();
                let route = ws
                    .expand_ssh_connection_tree(
                        Some(&target.id),
                        requested.clone(),
                        "Old name".into(),
                    )
                    .unwrap();
                let hop = &route.path_node_ids[0];
                let destination = &route.target_node_id;
                assert_eq!(ws.ssh_nodes[hop].title, "ops@jump.example.com");
                let mut jump = saved_connection_metadata("jump");
                jump.host = "jump.example.com".into();
                jump.name = "Production bastion".into();
                jump.auth = oxideterm_connections::SavedAuth::Agent;
                ws.connection_store
                    .upsert_imported_connection(jump)
                    .unwrap();
                requested.auth = AuthMethod::password("current-target");
                requested.proxy_chain.as_mut().unwrap()[0].auth =
                    AuthMethod::password("current-hop");
                attach_failing_ssh_terminal(ws, destination, window, cx);
                ws.workspace_runtime.update(cx, |runtime, _| {
                    runtime.reset_node_connection(destination);
                });
                // Stop at the existing route's lock, before any network preflight.
                ws.workspace_runtime.update(cx, |runtime, _| {
                    assert!(runtime.try_lock_connecting_node(hop));
                });
                ws.start_saved_connection_flow(
                    target.id.clone(),
                    TerminalLaunchOrigin::Manual,
                    requested.clone(),
                    target.name.clone(),
                    None,
                    false,
                    window,
                    cx,
                );
                ws.workspace_runtime
                    .update(cx, |runtime, _| runtime.unlock_connecting_node(hop));
                assert!(
                    ws.connections
                        .session_manager
                        .read(cx)
                        .status
                        .as_deref()
                        .is_some_and(|status| status.contains("NODE_LOCK_BUSY"))
                );
                assert_eq!(&ws.saved_ssh_nodes[&target.id], destination);
                assert_eq!(ws.node_router.root_node_ids(), [hop.clone()]);
                assert_eq!(ws.ssh_nodes[hop].title, "Production bastion");
                assert_eq!(ws.ssh_nodes[destination].title, target.name);
                ws.connection_store.delete("jump").unwrap();
                let metadata = ws.node_router.node_metadata(hop).unwrap();
                assert_eq!(
                    saved_tree_node_title(
                        &ws.connection_store,
                        &metadata.origin,
                        &metadata.username,
                        &metadata.host
                    ),
                    "ops@jump.example.com"
                );
                for (node, expected) in [(hop, "current-hop"), (destination, "current-target")] {
                    assert_eq!(
                        ws.node_router
                            .node_runtime_snapshot(node)
                            .unwrap()
                            .config
                            .auth,
                        AuthMethod::password(expected)
                    );
                }
                ws.node_router
                    .bind_sftp_session(destination, "files", None)
                    .unwrap();
                requested.proxy_chain.as_mut().unwrap()[0].host = "other.example.com".into();
                assert!(
                    prepare_saved_proxy_reuse(
                        &mut ws.saved_ssh_nodes,
                        &mut ws.ssh_nodes,
                        &ws.node_router,
                        &ws.connection_store,
                        &target.id,
                        &requested,
                        &target.name,
                    )
                    .is_none()
                );
                assert!(!ws.saved_ssh_nodes.contains_key(&target.id));
                assert_eq!(ws.ssh_nodes[destination].title, target.name);
                assert_eq!(
                    ws.node_router.path_to_node(destination).unwrap(),
                    route.path_node_ids
                );
                assert_eq!(
                    ws.node_router
                        .node_metadata(destination)
                        .unwrap()
                        .sftp_session_id
                        .as_deref(),
                    Some("files")
                );
            });
        });
    }

    #[test]
    fn restored_proxy_routes_prefer_current_chain_and_keep_independent_children() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = ConnectionStore::load(dir.path().join("connections.json")).unwrap();
        let mut target = saved_proxy_destination();
        target.proxy_chain[0].saved_connection_id = None;
        store.upsert_imported_connection(target).unwrap();
        let mut jump = saved_connection_metadata("same-endpoint");
        jump.host = "jump.example.com".into();
        jump.auth = oxideterm_connections::SavedAuth::Agent;
        store.upsert_imported_connection(jump).unwrap();
        let router = NodeRouter::new(SshConnectionRegistry::default());
        let expand = |host| {
            router
                .expand_manual_preset(
                    "destination",
                    vec![SshConfig::password(host, 22, "ops", "hop")],
                    SshConfig::password("shared.example.com", 22, "ops", "target"),
                )
                .unwrap()
        };
        let current = expand("jump.example.com");
        let older = expand("jump.example.com");
        let obsolete = expand("obsolete.example.com");
        let retained = expand("other.example.com");
        let child = NodeId::new("independent");
        router
            .runtime_store()
            .upsert_child_node_with_origin(
                retained.target_node_id.clone(),
                child.clone(),
                SshConfig::password("child.example.com", 22, "ops", "child"),
                NodeOrigin::DrillDown {
                    timestamp: 0,
                    saved_connection_id: None,
                    saved_prefix_count: None,
                },
            )
            .unwrap();
        let mut snapshot = router.export_tree_snapshot();
        for node in &mut snapshot.nodes {
            node.created_at_ms = if node.id == current.target_node_id {
                2
            } else if node.id == older.target_node_id {
                1
            } else {
                3
            };
        }
        let winners = deduplicate_restored_routes(&mut snapshot, &store);
        assert_eq!(winners["destination"], current.target_node_id);
        assert_eq!(
            snapshot.root_ids,
            [
                current.path_node_ids[0].clone(),
                retained.path_node_ids[0].clone()
            ]
        );
        let restored = NodeRouter::new(SshConnectionRegistry::default());
        restored.apply_tree_snapshot(snapshot).unwrap();
        for id in older.path_node_ids.iter().chain(&obsolete.path_node_ids) {
            assert!(!restored.contains_node(id));
        }
        let mut path = retained.path_node_ids;
        path.push(child.clone());
        assert_eq!(restored.path_to_node(&child).unwrap(), path);
        let hop = restored.node_metadata(&current.path_node_ids[0]).unwrap();
        assert_eq!(
            saved_tree_node_title(&store, &hop.origin, &hop.username, &hop.host),
            "ops@jump.example.com"
        );
    }

    #[test]
    fn saved_node_route_rejects_a_different_proxy_chain() {
        let registry = SshConnectionRegistry::default();
        let router = NodeRouter::new(registry.clone());
        let jump_config = SshConfig {
            strict_host_key_checking: true,
            ..SshConfig::password("old-jump.example.com", 22, "ops", "pw")
        };
        let expansion = router
            .expand_manual_preset(
                "saved-a",
                vec![jump_config],
                SshConfig::password("target.example.com", 22, "ops", "pw"),
            )
            .unwrap();
        let mut requested = SshConfig {
            proxy_chain: Some(vec![ProxyHopConfig {
                totp: None,
                host: "old-jump.example.com".to_string(),
                port: 22,
                username: "ops".to_string(),
                auth: AuthMethod::password("pw"),
                agent_forwarding: false,
                identity_agent: None,
                agent_forwarding_socket: None,
                legacy_ssh_compatibility: false,
                ssh_algorithms: oxideterm_connections::SshAlgorithmPreferences::default(),
                strict_host_key_checking: true,
                trust_host_key: None,
                expected_host_key_fingerprint: None,
            }]),
            ..SshConfig::password("target.example.com", 22, "ops", "pw")
        };

        assert!(saved_node_route_matches_config(
            &router,
            &expansion.target_node_id,
            &requested,
        ));
        let hop_id = &expansion.path_node_ids[0];
        let hop = &mut requested.proxy_chain.as_mut().unwrap()[0];
        hop.trust_host_key = Some(false);
        hop.expected_host_key_fingerprint = Some("SHA256:accepted-jump".into());
        assert!(saved_node_route_matches_config(
            &router,
            &expansion.target_node_id,
            &requested
        ));
        updated_saved_node_config_for_connect(&router, &expansion.target_node_id, &requested)
            .unwrap();
        let approved = router.node_runtime_snapshot(hop_id).unwrap().config;
        assert_eq!(
            approved.expected_host_key_fingerprint.as_deref(),
            Some("SHA256:accepted-jump")
        );
        let active = registry.acquire(approved, ConnectionConsumer::NodeRouter(hop_id.0.clone()));
        active.set_physical(Arc::new(()));
        registry.mark_state(active.connection_id(), ConnectionState::Active);
        router
            .bind_connection(hop_id, active.connection_id())
            .unwrap();
        requested.proxy_chain.as_mut().unwrap()[0].expected_host_key_fingerprint =
            Some("SHA256:different-jump".into());
        assert!(!saved_node_route_matches_config(
            &router,
            &expansion.target_node_id,
            &requested
        ));
        requested.proxy_chain.as_mut().unwrap()[0].expected_host_key_fingerprint =
            Some("SHA256:accepted-jump".into());
        requested.proxy_chain.as_mut().unwrap()[0].legacy_ssh_compatibility = true;
        assert!(!saved_node_route_matches_config(
            &router,
            &expansion.target_node_id,
            &requested
        ));
        requested.proxy_chain.as_mut().unwrap()[0].legacy_ssh_compatibility = false;
        requested.proxy_chain.as_mut().unwrap()[0].host = "new-jump.example.com".into();
        assert!(!saved_node_route_matches_config(
            &router,
            &expansion.target_node_id,
            &requested,
        ));
    }

    #[test]
    fn indexed_saved_lookup_requires_current_owner_route_and_negotiation_policy() {
        let router = NodeRouter::new(SshConnectionRegistry::new(ConnectionPoolConfig::default()));
        let node_id = NodeId::new("saved-node");
        let requested = SshConfig::password("shared.example.com", 22, "ops", "new-secret");
        router.upsert_node_with_origin(
            node_id.clone(),
            SshConfig::password("shared.example.com", 22, "ops", "runtime-secret"),
            NodeOrigin::Restored {
                saved_connection_id: "saved-a".to_string(),
            },
        );
        let node = WorkspaceSshNode::new(
            Some("saved-a".to_string()),
            &requested,
            "Saved A".to_string(),
            Vec::new(),
            NodeReadiness::Ready,
        );
        let mut ssh_nodes = HashMap::from([(node_id.clone(), node)]);
        let saved_ssh_nodes = HashMap::from([
            ("saved-a".to_string(), node_id.clone()),
            ("saved-b".to_string(), node_id.clone()),
        ]);

        assert_eq!(
            reusable_indexed_saved_node_for_config(
                &saved_ssh_nodes,
                &ssh_nodes,
                &router,
                "saved-a",
                &requested,
            ),
            Some(node_id.clone())
        );
        assert_eq!(
            reusable_indexed_saved_node_for_config(
                &saved_ssh_nodes,
                &ssh_nodes,
                &router,
                "saved-b",
                &requested,
            ),
            None
        );

        let mut changed_legacy_policy = requested.clone();
        changed_legacy_policy.legacy_ssh_compatibility = true;
        let mut changed_algorithms = requested.clone();
        changed_algorithms.ssh_algorithms.mac = vec!["hmac-sha1".to_string()];
        for config in [changed_legacy_policy, changed_algorithms] {
            assert_eq!(
                reusable_indexed_saved_node_for_config(
                    &saved_ssh_nodes,
                    &ssh_nodes,
                    &router,
                    "saved-a",
                    &config,
                ),
                None,
            );
        }

        router
            .update_node_origin(
                &node_id,
                NodeOrigin::Restored {
                    saved_connection_id: "saved-b".to_string(),
                },
            )
            .unwrap();
        for owner in ["saved-a", "saved-b"] {
            assert_eq!(
                reusable_indexed_saved_node_for_config(
                    &saved_ssh_nodes,
                    &ssh_nodes,
                    &router,
                    owner,
                    &requested,
                ),
                None,
                "mismatched runtime and workspace owners: {owner}",
            );
        }
        ssh_nodes.get_mut(&node_id).unwrap().saved_connection_id = Some("saved-b".to_string());
        assert_eq!(
            reusable_indexed_saved_node_for_config(
                &saved_ssh_nodes,
                &ssh_nodes,
                &router,
                "saved-b",
                &requested,
            ),
            Some(node_id),
        );

        let stale_config = SshConfig::password("changed.example.com", 22, "ops", "new-secret");
        assert_eq!(
            reusable_indexed_saved_node_for_config(
                &saved_ssh_nodes,
                &ssh_nodes,
                &router,
                "saved-b",
                &stale_config,
            ),
            None
        );
    }

    #[test]
    fn metadata_only_saved_reuse_requires_owner_and_current_route() {
        let router = NodeRouter::new(SshConnectionRegistry::new(ConnectionPoolConfig::default()));
        let node_id = NodeId::new("saved-node");
        router.upsert_node_with_origin(
            node_id.clone(),
            SshConfig::password("shared.example.com", 22, "ops", "runtime-secret"),
            NodeOrigin::Restored {
                saved_connection_id: "saved-a".to_string(),
            },
        );
        let requested = SshConfig::password("shared.example.com", 22, "ops", "runtime-secret");
        let node = WorkspaceSshNode::new(
            Some("saved-a".to_string()),
            &requested,
            "Saved A".to_string(),
            Vec::new(),
            NodeReadiness::Ready,
        );
        let store_path = std::env::temp_dir().join(format!(
            "oxideterm-saved-reuse-{}.json",
            uuid::Uuid::new_v4()
        ));
        let store = oxideterm_connections::ConnectionStore::load_read_only(store_path)
            .expect("empty read-only connection store");
        let mut connection = saved_connection_metadata("saved-a");

        assert!(indexed_saved_node_matches_saved_connection(
            &router,
            &store,
            &node_id,
            &node,
            &connection,
            "saved-a",
        ));
        assert!(!indexed_saved_node_matches_saved_connection(
            &router,
            &store,
            &node_id,
            &node,
            &connection,
            "saved-b",
        ));

        connection
            .proxy_chain
            .push(oxideterm_connections::SavedProxyHop {
                saved_connection_id: None,
                totp_credential_id: None,
                host: "jump.example.com".to_string(),
                port: 22,
                username: "ops".to_string(),
                auth: oxideterm_connections::SavedAuth::Agent,
                agent_forwarding: false,
                identity_agent: None,
                agent_forwarding_socket: None,
                legacy_ssh_compatibility: false,
                ssh_algorithms: oxideterm_connections::SshAlgorithmPreferences::default(),
            });
        assert!(!indexed_saved_node_matches_saved_connection(
            &router,
            &store,
            &node_id,
            &node,
            &connection,
            "saved-a",
        ));
    }

    #[test]
    fn direct_root_reuse_accepts_unowned_nodes_and_rejects_foreign_saved_owners() {
        for (origin, foreign_owner_allowed) in [
            (
                NodeOrigin::Restored {
                    saved_connection_id: "saved-a".to_string(),
                },
                false,
            ),
            (NodeOrigin::Direct, true),
        ] {
            let router =
                NodeRouter::new(SshConnectionRegistry::new(ConnectionPoolConfig::default()));
            let node_id = NodeId::new("saved-node");
            let requested = SshConfig::password("shared.example.com", 22, "ops", "pw");
            router.upsert_node_with_origin(node_id.clone(), requested.clone(), origin);

            assert_eq!(
                reusable_direct_root_node_for_saved_config(&router, &requested, "saved-a"),
                Some(node_id.clone()),
            );
            assert_eq!(
                reusable_direct_root_node_for_saved_config(&router, &requested, "saved-b"),
                foreign_owner_allowed.then_some(node_id),
            );
        }
    }

    #[test]
    fn duplicated_local_cwd_preserves_wsl_shell_cwd_skips_host_process_fallback_and_falls_back_on_missing_local_dir()
     {
        use oxideterm_environment::CurrentDirectorySource;
        use std::path::PathBuf;

        // WSL keeps shell-reported Linux paths without running host Path::is_dir().
        assert_eq!(
            resolve_duplicated_local_cwd(
                true,
                Some((
                    PathBuf::from("/home/alice/project"),
                    CurrentDirectorySource::ShellIntegration,
                )),
                Some(PathBuf::from("/srv/fallback")),
                |_| false,
            ),
            Some(PathBuf::from("/home/alice/project")),
        );

        // WSL ignores host wsl.exe ProcessFallback and preserves the profile fallback or None (--cd ~).
        assert_eq!(
            resolve_duplicated_local_cwd(
                true,
                Some((
                    PathBuf::from(r"C:\Windows\System32"),
                    CurrentDirectorySource::ProcessFallback,
                )),
                Some(PathBuf::from("/srv/fallback")),
                |_| true,
            ),
            Some(PathBuf::from("/srv/fallback")),
        );
        assert_eq!(
            resolve_duplicated_local_cwd(
                true,
                Some((
                    PathBuf::from(r"C:\Windows\System32"),
                    CurrentDirectorySource::ProcessFallback,
                )),
                None,
                |_| true,
            ),
            None,
        );

        // Non-WSL local shells keep an existing live directory and fall back when deleted.
        let existing = PathBuf::from("/tmp/existing");
        let fallback = PathBuf::from("/tmp/fallback");
        let deleted = PathBuf::from("/tmp/deleted");
        assert_eq!(
            resolve_duplicated_local_cwd(
                false,
                Some((existing.clone(), CurrentDirectorySource::ProcessFallback)),
                Some(fallback.clone()),
                |path| path == existing.as_path() || path == fallback.as_path(),
            ),
            Some(existing.clone()),
        );
        assert_eq!(
            resolve_duplicated_local_cwd(
                false,
                Some((deleted.clone(), CurrentDirectorySource::ShellIntegration)),
                Some(fallback.clone()),
                |path| path == fallback.as_path(),
            ),
            Some(fallback.clone()),
        );
        assert_eq!(
            resolve_duplicated_local_cwd(
                false,
                Some((deleted, CurrentDirectorySource::ShellIntegration)),
                Some(PathBuf::from("/tmp/also-missing")),
                |_| false,
            ),
            None,
        );
    }
}
