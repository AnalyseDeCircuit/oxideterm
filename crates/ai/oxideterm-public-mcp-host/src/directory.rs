use super::*;
impl PublicMcpHost {
    pub fn connection_id(
        &mut self,
        client_ref: &ClientRef,
        connection_ref: &ConnectionRef,
        store: &ConnectionStore,
    ) -> Option<String> {
        self.connection_key(client_ref, connection_ref, store)?
            .strip_prefix(CONNECTION_KEY_SSH_PREFIX)
            .map(str::to_owned)
    }

    pub fn connection_key(
        &mut self,
        client_ref: &ClientRef,
        connection_ref: &ConnectionRef,
        store: &ConnectionStore,
    ) -> Option<String> {
        let (owner, key) = self.connection_ids.get(connection_ref)?;
        if owner != client_ref {
            return None;
        }
        let key = key.clone();
        if connections::connection_timestamp(store, &key).is_none() {
            self.remove_connection_ref(client_ref, connection_ref, &key);
            return None;
        }
        Some(key)
    }

    pub fn ensure_connection_ref(
        &mut self,
        client_ref: &ClientRef,
        internal_key: String,
    ) -> ConnectionRef {
        let connection_ref = self
            .connection_refs
            .entry((client_ref.clone(), internal_key.clone()))
            .or_default()
            .clone();
        self.connection_ids
            .entry(connection_ref.clone())
            .or_insert_with(|| (client_ref.clone(), internal_key));
        connection_ref
    }

    pub fn remove_client_connection_refs(&mut self, client_ref: &ClientRef) {
        let removed_refs = self
            .connection_refs
            .extract_if(|(owner, _), _| owner == client_ref)
            .map(|(_, connection_ref)| connection_ref)
            .collect::<HashSet<_>>();
        self.connection_ids
            .retain(|connection_ref, _| !removed_refs.contains(connection_ref));
    }

    pub fn remove_client_quick_command_refs(&mut self, client_ref: &ClientRef) {
        let mut directory = self.quick_commands.lock();
        let removed_refs = directory
            .quick_command_refs
            .extract_if(|(owner, _), _| owner == client_ref)
            .map(|(_, quickcommand_ref)| quickcommand_ref)
            .collect::<HashSet<_>>();
        directory
            .quick_command_ids
            .retain(|quickcommand_ref, _| !removed_refs.contains(quickcommand_ref));
    }

    pub fn target_label(
        &self,
        client_ref: &ClientRef,
        target: &str,
        store: &ConnectionStore,
        node_router: &NodeRouter,
        plugin_registry: &plugin_host::NativePluginRegistry,
        forwarding_service: &dyn PublicMcpForwardPort,
    ) -> String {
        if let Some(quickcommand_ref) = target
            .split_whitespace()
            .next()
            .and_then(|value| value.parse::<QuickCommandRef>().ok())
            && let Some((owner, command_id)) = self
                .quick_commands
                .lock()
                .quick_command_ids
                .get(&quickcommand_ref)
                .cloned()
            && &owner == client_ref
            && let Ok(snapshot) = oxideterm_quick_commands::load_snapshot(&self.settings_path)
            && let Some(command) = snapshot
                .commands
                .into_iter()
                .find(|command| command.id == command_id)
        {
            // The frozen expanded command, when present, is rendered by ApprovalReview.
            return command.name;
        }
        let connection_target = target.split_whitespace().next().unwrap_or(target);
        if let Ok(target_ref) =
            connection_target.parse::<oxideterm_public_mcp::DiscoveryTargetRef>()
            && let Some(entry) = self.resolve_discovery_target(client_ref, &target_ref)
        {
            return format!("{} · {}", entry.source_name, entry.label);
        }
        if let Ok(connection_ref) = connection_target.parse::<ConnectionRef>()
            && let Some((owner, connection_key)) = self.connection_ids.get(&connection_ref)
            && owner == client_ref
        {
            if let Some(connection_id) = connection_key.strip_prefix(CONNECTION_KEY_SSH_PREFIX)
                && let Some(connection) = store.get(connection_id)
            {
                return format!(
                    "{} ({}@{}:{})",
                    connection.name, connection.username, connection.host, connection.port
                );
            }
            if let Some(profile_id) = connection_key.strip_prefix(CONNECTION_KEY_SERIAL_PREFIX)
                && let Some(profile) = store
                    .serial_profiles()
                    .iter()
                    .find(|profile| profile.id == profile_id)
            {
                return format!(
                    "{} ({} @ {})",
                    profile.name, profile.port_path, profile.baud_rate
                );
            }
            if let Some(profile_id) = connection_key.strip_prefix(CONNECTION_KEY_TELNET_PREFIX)
                && let Some(profile) = store
                    .telnet_profiles()
                    .iter()
                    .find(|profile| profile.id == profile_id)
            {
                return format!("{} ({}:{})", profile.name, profile.host, profile.port);
            }
            if let Some(profile_id) = connection_key.strip_prefix(CONNECTION_KEY_MOSH_PREFIX)
                && let Some(profile) = store
                    .mosh_profiles()
                    .iter()
                    .find(|profile| profile.id == profile_id)
            {
                return format!(
                    "{} ({}@{}:{})",
                    profile.name, profile.username, profile.host, profile.ssh_port
                );
            }
            if let Some(profile_id) = connection_key.strip_prefix(CONNECTION_KEY_ET_PREFIX)
                && let Some(profile) = store.get_et_profile(profile_id)
            {
                return format!(
                    "{} ({}@{}:{})",
                    profile.name, profile.username, profile.host, profile.ssh_port
                );
            }
            if let Some(profile_id) = connection_key.strip_prefix(CONNECTION_KEY_DESKTOP_PREFIX)
                && let Some(profile) = store
                    .remote_desktop_profiles()
                    .iter()
                    .find(|profile| profile.id == profile_id)
            {
                return format!(
                    "{} ({}://{}:{})",
                    profile.name,
                    profile.protocol.provider_id(),
                    profile.host,
                    profile.port
                );
            }
        }
        if let Ok(terminal_ref) = connection_target.parse::<TerminalRef>()
            && let Some(record) = self.observable_terminal(client_ref, &terminal_ref)
            && &record.client_ref == client_ref
        {
            let action = target
                .strip_prefix(connection_target)
                .unwrap_or_default()
                .trim();
            return format!("{} ({}) {}", record.title, record.transport, action)
                .trim()
                .to_owned();
        }
        if let Ok(desktop_ref) = connection_target.parse::<DesktopRef>()
            && let Some(record) = self.desktop(client_ref, &desktop_ref)
            && &record.client_ref == client_ref
        {
            let action = target
                .strip_prefix(connection_target)
                .unwrap_or_default()
                .trim();
            return format!("{} {}", record.title, action).trim().to_owned();
        }
        let (addon_target, addon_action) = target.split_once(' ').unwrap_or((target, ""));
        if let Ok(addon_ref) = addon_target.parse::<AddonRef>()
            && let Some((owner, plugin_id)) = self.addon_ids.get(&addon_ref)
            && owner == client_ref
            && let Some(plugin) = plugin_registry
                .plugins()
                .iter()
                .find(|plugin| &plugin.manifest.id == plugin_id)
        {
            return format!(
                "{} ({}) {}",
                plugin.manifest.name, plugin.manifest.id, addon_action
            )
            .trim()
            .to_owned();
        }
        let (forward_target, forward_action) = target.split_once(' ').unwrap_or((target, ""));
        if let Ok(forward_ref) = forward_target.parse::<ForwardRef>()
            && let Some(record) = self
                .runtime_handles
                .lock()
                .forwards
                .get(&forward_ref)
                .filter(|record| record.client_ref == *client_ref)
                .cloned()
            && let Some(rule) = forwarding_service
                .public_mcp_rules_for_node(&record.node_id)
                .into_iter()
                .find(|rule| rule.id == record.forward_id)
        {
            let destination = match rule.forward_type {
                oxideterm_forwarding::ForwardType::Dynamic => "SOCKS".to_owned(),
                oxideterm_forwarding::ForwardType::Local
                | oxideterm_forwarding::ForwardType::Remote => {
                    format!("{}:{}", rule.target_host, rule.target_port)
                }
            };
            return format!(
                "{}:{} → {} {}",
                rule.bind_address, rule.bind_port, destination, forward_action
            )
            .trim()
            .to_owned();
        }
        let (file_target, file_action) = target.split_once(' ').unwrap_or((target, ""));
        if let Ok(file_session_ref) = file_target.parse::<FileSessionRef>()
            && let Some(record) = self
                .runtime_handles
                .lock()
                .file_sessions
                .get(&file_session_ref)
                .filter(|record| record.client_ref == *client_ref)
                .cloned()
        {
            return format!(
                "SFTP {} {}",
                record.root.as_deref().unwrap_or("opening"),
                file_action
            )
            .trim()
            .to_owned();
        }
        if let Ok(workspace_ref) = file_target.parse::<WorkspaceRef>()
            && let Some(record) = self
                .runtime_handles
                .lock()
                .workspaces
                .get(&workspace_ref)
                .filter(|record| record.client_ref == *client_ref)
                .cloned()
        {
            return format!("IDE {} {}", record.root, file_action)
                .trim()
                .to_owned();
        }
        let node_target = target.split_whitespace().next().unwrap_or(target);
        if let Ok(node_ref) = node_target.parse::<NodeRef>()
            && let Some(lease) = node_lease_for_client(&self.runtime_handles, client_ref, &node_ref)
            && let Some(metadata) = node_router.node_metadata(&lease.node_id)
        {
            return format!("{}@{}:{}", metadata.username, metadata.host, metadata.port);
        }
        target.to_owned()
    }
}

// Only the directory fields cross the worker boundary. Search-only fields never enter the reply.
struct DirectoryRow {
    entry: PublicConnectionDirectoryEntry,
    search_fields: Vec<String>,
}

impl DirectoryRow {
    fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || std::iter::once(&self.entry.name)
                .chain(&self.entry.group)
                .chain(&self.entry.tags)
                .chain(&self.search_fields)
                .any(|value| value.to_lowercase().contains(query))
    }
}

impl PublicMcpHost {
    pub fn read_connection_directory(
        &mut self,
        background: &PublicMcpBackground,
        store: &ConnectionStore,
        discovery: &Arc<oxideterm_discovery::DiscoveryService>,
        request: DomainRequest,
    ) {
        enum Snapshot {
            Browse(Vec<DirectoryRow>),
            Describe(Result<serde_json::Value, &'static str>),
        }
        let snapshot = match &request.call {
            PublicToolCall::BrowseConnections(args) => {
                if args.origin
                    == Some(oxideterm_public_mcp::calls::ConnectionDirectoryOrigin::Discovered)
                {
                    Snapshot::Browse(Vec::new())
                } else {
                    Snapshot::Browse(self.directory_rows(&request.client_ref, store, args))
                }
            }
            PublicToolCall::DescribeConnection(args) => {
                let Some(key) =
                    self.connection_key(&request.client_ref, &args.connection_ref, store)
                else {
                    request.finish(ToolEnvelope::failed("The connection handle is unavailable"));
                    return;
                };
                Snapshot::Describe(describe_connection(store, &args.connection_ref, &key))
            }
            _ => unreachable!(),
        };
        let discovery = discovery.clone();
        let directory = match &request.call {
            PublicToolCall::BrowseConnections(args) if args.origin.is_some() => Some(
                self.discovery_directories
                    .lock()
                    .entry(request.client_ref.clone())
                    .or_default()
                    .clone(),
            ),
            _ => None,
        };
        let admission = background.admission.clone();
        background.forwarding_runtime.spawn_blocking(move || {
            if request.is_cancelled() {
                return;
            }
            let result = match (&request.call, snapshot) {
                (PublicToolCall::BrowseConnections(args), Snapshot::Browse(rows)) => {
                    use oxideterm_public_mcp::calls::ConnectionDirectoryOrigin;
                    let query = args
                        .query
                        .as_deref()
                        .unwrap_or_default()
                        .trim()
                        .to_lowercase();
                    let saved = rows
                        .into_iter()
                        .filter(|row| row.matches(&query))
                        .map(|row| row.entry)
                        .collect();
                    if let (Some(handles), Some(origin)) = (&directory, args.origin) {
                        let sources = if origin == ConnectionDirectoryOrigin::Saved {
                            Vec::new()
                        } else {
                            discovery.ensure_visible();
                            discovery.directory_snapshot()
                        };
                        crate::discovered_directory::page(handles, args, saved, sources)
                    } else {
                        Ok(json!({ "connections": saved }))
                    }
                }
                (PublicToolCall::DescribeConnection(_), Snapshot::Describe(result)) => {
                    result.map_err(str::to_owned)
                }
                _ => unreachable!(),
            };
            let suspended = admission.lock();
            if request.is_cancelled() {
                return;
            }
            if *suspended {
                request.finish(ToolEnvelope::failed("The OxideTerm workspace is locked"));
                return;
            }
            match result {
                Ok(data) => finish_serialized(request, data),
                Err(error) => request.finish(ToolEnvelope::failed(error)),
            }
        });
    }

    fn directory_rows(
        &mut self,
        client: &ClientRef,
        store: &ConnectionStore,
        args: &oxideterm_public_mcp::calls::BrowseConnectionsArgs,
    ) -> Vec<DirectoryRow> {
        let types = args
            .connection_types
            .iter()
            .map(|ty| ty.to_ascii_lowercase())
            .collect::<HashSet<_>>();
        let searching = args.query.as_deref().is_some_and(|q| !q.trim().is_empty());
        let mut live = HashSet::new();
        let mut rows = Vec::new();
        // Fix references before dispatch; a delayed worker must not revive revoked handles.
        let mut add = |prefix: &str,
                       id: &str,
                       connection_type: &'static str,
                       name: &str,
                       group: &Option<String>,
                       tags: &[String],
                       last_used: Option<chrono::DateTime<chrono::Utc>>,
                       fields: &dyn Fn() -> Vec<String>| {
            let key = format!("{prefix}{id}");
            if types.is_empty() || types.contains(connection_type) {
                rows.push(DirectoryRow {
                    entry: PublicConnectionDirectoryEntry {
                        connection_ref: self.ensure_connection_ref(client, key.clone()),
                        name: name.to_owned(),
                        group: group.clone(),
                        connection_type,
                        tags: tags.to_vec(),
                        last_used_at: last_used.map(|time| time.to_rfc3339()),
                    },
                    search_fields: if searching { fields() } else { Vec::new() },
                });
            }
            live.insert(key);
        };
        for p in store.connections() {
            add(
                CONNECTION_KEY_SSH_PREFIX,
                &p.id,
                CONNECTION_TYPE_SSH,
                &p.name,
                &p.group,
                &p.tags,
                p.last_used_at,
                &|| vec![p.host.clone(), p.username.clone()],
            );
        }
        for p in store.serial_profiles() {
            add(
                CONNECTION_KEY_SERIAL_PREFIX,
                &p.id,
                CONNECTION_TYPE_SERIAL,
                &p.name,
                &p.group,
                &[],
                p.last_used_at,
                &|| vec![p.port_path.clone(), p.baud_rate.to_string()],
            );
        }
        for p in store.telnet_profiles() {
            add(
                CONNECTION_KEY_TELNET_PREFIX,
                &p.id,
                CONNECTION_TYPE_TELNET,
                &p.name,
                &p.group,
                &[],
                p.last_used_at,
                &|| vec![p.host.clone(), p.port.to_string()],
            );
        }
        for p in store.mosh_profiles() {
            add(
                CONNECTION_KEY_MOSH_PREFIX,
                &p.id,
                CONNECTION_TYPE_MOSH,
                &p.name,
                &p.group,
                &[],
                p.last_used_at,
                &|| vec![p.host.clone(), p.username.clone(), p.ssh_port.to_string()],
            );
        }
        for p in store.et_profiles() {
            add(
                CONNECTION_KEY_ET_PREFIX,
                &p.id,
                CONNECTION_TYPE_ET,
                &p.name,
                &p.group,
                &[],
                p.last_used_at,
                &|| {
                    vec![
                        p.host.clone(),
                        p.username.clone(),
                        p.ssh_port.to_string(),
                        p.et_port.to_string(),
                    ]
                },
            );
        }
        for p in store.remote_desktop_profiles() {
            add(
                CONNECTION_KEY_DESKTOP_PREFIX,
                &p.id,
                p.protocol.provider_id(),
                &p.name,
                &p.group,
                &[],
                p.last_used_at,
                &|| vec![p.host.clone(), p.port.to_string()],
            );
        }
        for (_, reference) in self
            .connection_refs
            .extract_if(|(owner, key), _| owner == client && !live.contains(key))
        {
            self.connection_ids.remove(&reference);
        }
        rows
    }
}

fn describe_connection(
    store: &ConnectionStore,
    connection_ref: &ConnectionRef,
    connection_key: &str,
) -> Result<serde_json::Value, &'static str> {
    if let Some(connection_id) = connection_key.strip_prefix(CONNECTION_KEY_SSH_PREFIX)
        && let Some(connection) = store.get(connection_id)
    {
        let projection = connections::ssh_connection_projection(
            connection_ref,
            connections::connection_revision(store, connection_key)
                .unwrap_or_else(|| "unavailable".to_owned()),
            connection,
        );
        return Ok(json!({ "connection": projection }));
    }
    if let Some(profile_id) = connection_key.strip_prefix(CONNECTION_KEY_SERIAL_PREFIX)
        && let Some(profile) = store
            .serial_profiles()
            .iter()
            .find(|profile| profile.id == profile_id)
    {
        return Ok(json!({
            "connection": {
                "connection_ref": connection_ref,
                "revision": connections::connection_revision(store, connection_key),
                "type": CONNECTION_TYPE_SERIAL,
                "name": profile.name,
                "group": profile.group,
                "notes": profile.notes,
                "port_path": profile.port_path,
                "baud_rate": profile.baud_rate,
                "data_bits": profile.data_bits,
                "stop_bits": profile.stop_bits,
                "parity": profile.parity,
                "flow_control": profile.flow_control,
                "connect_on_open": profile.connect_on_open,
                "color": profile.color,
                "icon_background_color": profile.icon_background_color,
                "icon": profile.icon,
                "last_used_at": profile.last_used_at.map(|time| time.to_rfc3339()),
            }
        }));
    }
    if let Some(profile_id) = connection_key.strip_prefix(CONNECTION_KEY_TELNET_PREFIX)
        && let Some(profile) = store
            .telnet_profiles()
            .iter()
            .find(|profile| profile.id == profile_id)
    {
        return Ok(json!({
            "connection": {
                "connection_ref": connection_ref,
                "revision": connections::connection_revision(store, connection_key),
                "type": CONNECTION_TYPE_TELNET,
                "name": profile.name,
                "group": profile.group,
                "notes": profile.notes,
                "host": profile.host,
                "port": profile.port,
                "terminal": connections::terminal_options_projection(&profile.terminal),
                "connect_on_open": profile.connect_on_open,
                "color": profile.color,
                "icon_background_color": profile.icon_background_color,
                "icon": profile.icon,
                "last_used_at": profile.last_used_at.map(|time| time.to_rfc3339()),
            }
        }));
    }
    if let Some(profile_id) = connection_key.strip_prefix(CONNECTION_KEY_MOSH_PREFIX)
        && let Some(profile) = store
            .mosh_profiles()
            .iter()
            .find(|profile| profile.id == profile_id)
    {
        return Ok(json!({
            "connection": {
                "connection_ref": connection_ref,
                "revision": connections::connection_revision(store, connection_key),
                "type": CONNECTION_TYPE_MOSH,
                "name": profile.name,
                "group": profile.group,
                "notes": profile.notes,
                "host": profile.host,
                "ssh_port": profile.ssh_port,
                "username": profile.username,
                "auth": connections::auth_projection(&profile.auth),
                "server_executable": profile.server_executable,
                "default_project_directory": profile.default_project_directory,
                "udp_host_override": profile.udp_host_override,
                "udp_port": profile.udp_port,
                "ip_family": profile.ip_family,
                "prediction": profile.prediction,
                "locale": profile.locale,
                "identity_agent": profile.identity_agent,
                "legacy_ssh_compatibility": profile.legacy_ssh_compatibility,
                "color": profile.color,
                "icon_background_color": profile.icon_background_color,
                "icon": profile.icon,
                "last_used_at": profile.last_used_at.map(|time| time.to_rfc3339()),
            }
        }));
    }
    if let Some(profile_id) = connection_key.strip_prefix(CONNECTION_KEY_ET_PREFIX)
        && let Some(profile) = store.get_et_profile(profile_id)
    {
        let jumphost = profile.jumphost.as_ref().map(|jump| {
            json!({
                "host": jump.host,
                "ssh_port": jump.ssh_port,
                "et_port": jump.et_port,
                "username": jump.username,
                "auth": connections::auth_projection(&jump.auth),
                "server_executable": jump.server_executable,
                "server_fifo": jump.server_fifo,
            })
        });
        return Ok(json!({
            "connection": {
                "connection_ref": connection_ref,
                "revision": connections::connection_revision(store, connection_key),
                "type": CONNECTION_TYPE_ET,
                "name": profile.name,
                "group": profile.group,
                "notes": profile.notes,
                "host": profile.host,
                "ssh_port": profile.ssh_port,
                "username": profile.username,
                "auth": connections::auth_projection(&profile.auth),
                "proxy_chain": connections::proxy_chain_projection(&profile.proxy_chain),
                "et_port": profile.et_port,
                "et_host_override": profile.et_host_override,
                "server_executable": profile.server_executable,
                "default_project_directory": profile.default_project_directory,
                "server_fifo": profile.server_fifo,
                "ip_family": profile.ip_family,
                "disconnect_timeout_secs": profile.disconnect_timeout_secs,
                "jumphost": jumphost,
                "tunnels": profile.tunnels,
                "reverse_tunnels": profile.reverse_tunnels,
                "terminal": connections::terminal_options_projection(&profile.terminal),
                "identity_agent": profile.identity_agent,
                "legacy_ssh_compatibility": profile.legacy_ssh_compatibility,
                "color": profile.color,
                "icon_background_color": profile.icon_background_color,
                "icon": profile.icon,
                "last_used_at": profile.last_used_at.map(|time| time.to_rfc3339()),
            }
        }));
    }
    if let Some(profile_id) = connection_key.strip_prefix(CONNECTION_KEY_DESKTOP_PREFIX)
        && let Some(profile) = store
            .remote_desktop_profiles()
            .iter()
            .find(|profile| profile.id == profile_id)
    {
        return Ok(json!({
            "connection": {
                "connection_ref": connection_ref,
                "revision": connections::connection_revision(store, connection_key),
                "type": profile.protocol.provider_id(),
                "name": profile.name,
                "group": profile.group,
                "notes": profile.notes,
                "host": profile.host,
                "port": profile.port,
                "username": profile.username,
                "domain": profile.domain,
                "credential_configured": profile.has_configured_password(),
                "read_only": profile.read_only,
                "options": connections::remote_desktop_options_projection(&profile.session_options),
                "color": profile.color,
                "icon_background_color": profile.icon_background_color,
                "icon": profile.icon,
                "last_used_at": profile.last_used_at.map(|time| time.to_rfc3339()),
            }
        }));
    }
    Err("The saved connection no longer exists")
}
