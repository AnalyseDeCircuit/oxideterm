// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use oxideterm_ssh::NodeId;
use std::path::PathBuf;

// Storage remains lossless across provider versions; only declared fields reach the process.
pub(super) fn connection_fields(
    schema: &plugin_host::NativePluginDeclarativeUiSchema,
) -> BTreeMap<String, bool> {
    fn collect(
        controls: &[plugin_host::NativePluginDeclarativeUiControl],
        section: &str,
        fields: &mut BTreeMap<String, bool>,
    ) {
        for control in controls {
            if matches!(
                control.kind.as_str(),
                "text"
                    | "password"
                    | "number"
                    | "checkbox"
                    | "switch"
                    | "select"
                    | "radioGroup"
                    | "radio-group"
                    | "segmentedControl"
                    | "segmented-control"
                    | "slider"
                    | "textarea"
                    | "codeEditor"
                    | "code-editor"
                    | "searchBar"
                    | "search-bar"
            ) && let Some(id) = &control.id
            {
                fields.insert(format!("{section}/{id}"), control.kind == "password");
            }
            collect(&control.children, section, fields);
        }
    }
    let mut fields = BTreeMap::new();
    collect(&schema.controls, "root", &mut fields);
    for section in &schema.sections {
        collect(&section.controls, &section.id, &mut fields);
    }
    fields
}

pub(super) fn ssh_terminal_command(value: &serde_json::Value) -> Option<(NodeId, String)> {
    if value.get("shell")?.as_str()? != "posix" {
        return None;
    }
    let node = NodeId::new(value.get("nodeId")?.as_str()?.to_string());
    let argv = <Vec<&str> as serde::Deserialize>::deserialize(value.get("argv")?).ok()?;
    // This is typed into an interactive shell: control characters can edit or submit
    // the command line before shell quoting has any effect.
    if argv.first().is_none_or(|arg| arg.is_empty())
        || argv.iter().any(|arg| arg.chars().any(char::is_control))
    {
        return None;
    }
    Some((
        node,
        argv.iter()
            .map(|arg| oxideterm_environment::shell_quote(arg))
            .collect::<Vec<_>>()
            .join(" "),
    ))
}

pub enum ConnectionLaunch {
    Workbench {
        initial_status: Option<&'static str>,
    },
    Local {
        path: PathBuf,
        arguments: Vec<String>,
    },
    Ssh {
        node: NodeId,
        command: String,
    },
    Failed,
}

// Never expose raw provider arguments to the window or retain them in the session.
pub struct PendingOpen {
    instance: String,
    profile: PluginConnectionProfile,
    credentials: BTreeMap<String, SecretString>,
}

impl PendingOpen {
    pub fn instance(&self) -> &str {
        &self.instance
    }

    pub fn database_tunnel_target(
        &self,
        default_port: Option<u16>,
    ) -> Option<(NodeId, String, u16)> {
        // Only non-secret form fields may influence host-side tunnel routing.
        let (mut ssh_node, mut parent, mut host, mut port) = (None, None, None, None);
        for (key, value) in &self.profile.config {
            match database_field_name(key) {
                "sshNodeId" => ssh_node = Some(value),
                "parentNodeId" => parent = Some(value),
                "host" => host = Some(value),
                "port" => port = Some(value),
                _ => {}
            }
        }
        let node = ssh_node.or(parent)?.as_str().filter(|s| !s.is_empty())?;
        let host = host?.as_str().filter(|s| !s.is_empty())?;
        let port = port
            .and_then(|p| {
                p.as_u64()
                    .and_then(|p| u16::try_from(p).ok())
                    .or_else(|| p.as_str()?.parse::<u16>().ok())
            })
            .or(default_port)?;
        Some((NodeId::new(node.to_owned()), host.to_owned(), port))
    }

    pub fn into_database_params(
        self,
        command_prefix: Option<String>,
        tunnel: Option<(String, u16)>,
    ) -> crate::database_backend::PluginDbConnectParams {
        let mut args = serde_json::json!({
            "connectionTypeId": self.profile.type_id,
            "readOnly": false,
        });
        if let Some((host, port)) = tunnel {
            args["tunnel"] = serde_json::json!({ "localHost": host, "localPort": port });
        }
        // Move the approved fields into the driver's wiping owner without cloning secrets.
        let mut fields = serde_json::Map::new();
        for (key, value) in self.profile.config {
            fields.insert(database_field_name(&key).to_owned(), value);
        }
        for (key, secret) in self.credentials {
            let value = serde_json::Value::String(std::mem::take(&mut *secret.into_zeroizing()));
            if let Some(mut replaced) = fields.insert(database_field_name(&key).to_owned(), value) {
                oxideterm_plugin_protocol::zeroize_json_value(&mut replaced);
            }
        }
        args["fields"] = serde_json::Value::Object(fields);
        crate::database_backend::PluginDbConnectParams::new(args, command_prefix)
    }
}

fn database_field_name(key: &str) -> &str {
    key.rsplit_once('/').map_or(key, |(_, name)| name)
}

impl PluginConnections {
    pub fn insert_session(
        &mut self,
        instance: String,
        profile: PluginConnectionProfile,
        definition: Option<plugin_host::NativePluginConnectionDef>,
        tab: TabId,
    ) {
        // Each opening owns its provider resource independently of saved profile identity.
        self.sessions.insert(
            instance,
            PluginConnectionSession {
                plugin_id: profile.plugin_id,
                profile_id: profile.id,
                title: profile.name,
                schema: None,
                localized_schema: std::cell::RefCell::new(None),
                started: false,
                cancel: tokio_util::sync::CancellationToken::new(),
                status: if definition.is_some() {
                    "connecting"
                } else {
                    "unavailable"
                },
                summary: None,
                error_message: None,
                busy: false,
                has_unsaved_changes: false,
                parent_node_id: None,
                ssh_lease: None,
                definition,
                terminal: None,
                tab: Some(tab),
            },
        );
    }

    pub fn pending(&self) -> Vec<String> {
        self.sessions
            .iter()
            .filter(|(_, s)| !s.started && s.is_connecting_like() && !s.cancel.is_cancelled())
            .map(|(id, _)| id.clone())
            .collect()
    }

    pub fn finish_open(
        &mut self,
        instance: &str,
        terminal: Option<(TabId, SharedTerminalSession)>,
        workbench_status: Option<&'static str>,
        error_message: Option<String>,
    ) -> bool {
        let Some(session) = self.sessions.get_mut(instance) else {
            return false;
        };
        if !session.is_connecting_like() || session.cancel.is_cancelled() {
            return false;
        }
        let has_terminal = terminal.is_some();
        let connected = workbench_status.is_some() || has_terminal;
        if let Some((tab, terminal)) = terminal {
            session.tab = Some(tab);
            session.terminal = Some(terminal);
        }
        if let Some(initial_status) = workbench_status {
            session.status = initial_status;
            session.error_message = None;
        } else if has_terminal {
            session.status = "connected";
            session.error_message = None;
        } else {
            session.status = "failed";
            session.error_message = error_message;
            session.busy = false;
            session.has_unsaved_changes = false;
            session.ssh_lease = None;
        }
        connected
    }
}

impl PluginWorkspaceEntity {
    pub fn prepare_connection_open(
        &mut self,
        instance: String,
        store: &ConnectionStore,
    ) -> Option<PendingOpen> {
        let registry = self.registry_snapshot();
        let session = self.connections.sessions.get_mut(&instance)?;
        if session.started || !session.is_connecting_like() || session.cancel.is_cancelled() {
            return None;
        }
        let Some(plugin) = registry
            .plugins()
            .iter()
            .find(|p| p.manifest.id == session.plugin_id)
        else {
            session.status = "unavailable";
            return None;
        };
        if plugin.state != plugin_host::NativePluginState::Active {
            if !matches!(
                plugin.state,
                plugin_host::NativePluginState::ReadyProcess
                    | plugin_host::NativePluginState::Loading
            ) {
                session.status = "unavailable";
            }
            return None;
        }
        let Some(mut profile) = store
            .plugin_profiles()
            .iter()
            .find(|p| p.id == session.profile_id && p.plugin_id == session.plugin_id)
            .cloned()
        else {
            session.status = "unavailable";
            return None;
        };
        if !profile.name.is_empty() {
            session.title = profile.name.clone();
        }
        let Some(definition) = plugin
            .manifest
            .contributes
            .as_ref()
            .and_then(|c| c.connections.as_ref())
            .and_then(|defs| defs.iter().find(|def| def.id == profile.type_id))
        else {
            session.status = "unavailable";
            return None;
        };
        session.definition = Some(definition.clone());
        let fields = connection_fields(&definition.form);
        let Ok(credentials) = store
            .plugin_connection_credentials_for_fields(&profile.id, |field| {
                fields.get(field) == Some(&true)
            })
        else {
            session.status = "failed";
            return None;
        };
        // Raw credentials are handed only to an explicitly approved provider.
        if !credentials.is_empty()
            && !plugin
                .config
                .approved_capabilities
                .iter()
                .any(|c| c == "credentials.raw.read")
        {
            session.status = "failed";
            return None;
        }
        profile.config.retain(|field, _| {
            fields.get(field) == Some(&false) && !profile.credential_refs.contains_key(field)
        });
        Some(PendingOpen {
            instance,
            profile,
            credentials,
        })
    }

    pub fn prepare_connection_reconnect(
        &mut self,
        instance: &str,
        store: &ConnectionStore,
    ) -> Option<PendingOpen> {
        let session = self.connections.sessions.get_mut(instance)?;
        if !session.supports_reconnect() || session.is_connecting_like() {
            return None;
        }
        session.cancel.cancel();
        session.cancel = tokio_util::sync::CancellationToken::new();
        session.started = false;
        session.status = "reconnecting";
        session.error_message = None;
        session.busy = false;
        session.has_unsaved_changes = false;
        session.ssh_lease = None;
        session.clear_schema();
        if let Some(terminal) = session.terminal.take() {
            terminal.lock().shutdown();
        }
        self.prepare_connection_open(instance.to_string(), store)
    }

    pub fn open_prepared_connection(
        &mut self,
        open: PendingOpen,
        resolver: plugin_runtime::NativeHostApiResolver,
    ) {
        let PendingOpen {
            instance,
            profile,
            credentials,
        } = open;
        let Some(session) = self.connections.sessions.get_mut(&instance) else {
            return;
        };
        if session.cancel.is_cancelled()
            || session.started
            || !session.is_connecting_like()
            || session.plugin_id != profile.plugin_id
            || session.profile_id != profile.id
        {
            return;
        }
        session.started = true;
        let cancel = session.cancel.clone();
        let secrets: BTreeMap<_, _> = credentials
            .iter()
            .map(|(key, secret)| (key, secret.expose_secret()))
            .collect();
        let arguments = serde_json::json!({
            "instanceId": instance,
            "profileId": profile.id,
            "typeId": profile.type_id,
            "config": profile.config,
            "credentials": secrets,
        });
        self.start_connection_open(profile.plugin_id, instance, arguments, cancel, resolver);
    }

    pub fn disconnect_connection(&mut self, instance: &str) -> Option<String> {
        let session = self.connections.sessions.get_mut(instance)?;
        let was_open = session.is_live();
        session.cancel.cancel();
        session.status = "disconnected";
        session.error_message = None;
        session.busy = false;
        session.has_unsaved_changes = false;
        session.ssh_lease = None;
        session.clear_schema();
        if let Some(terminal) = session.terminal.take() {
            terminal.lock().shutdown();
        }
        let plugin = session.plugin_id.clone();
        let started = session.started;
        self.ui_state_mut().remove_surface(&plugin, "tab", instance);
        (was_open && started).then_some(plugin)
    }

    pub fn connection_launch(
        &mut self,
        plugin: &str,
        instance: &str,
        value: &serde_json::Value,
    ) -> Option<(Option<TabId>, String, ConnectionLaunch)> {
        let registry = self.registry_snapshot();
        let session = self.connections.sessions.get_mut(instance)?;
        if session.plugin_id != plugin
            || !session.is_connecting_like()
            || !session.started
            || session.cancel.is_cancelled()
        {
            return None;
        }
        let launch = (|| {
            let info = registry.plugins().iter().find(|p| {
                p.manifest.id == plugin && p.state == plugin_host::NativePluginState::Active
            })?;
            match value.get("kind")?.as_str()? {
                "workbench" => {
                    let schema = serde::Deserialize::deserialize(value.get("schema")?).ok()?;
                    plugin_host::validate_native_plugin_declarative_ui_schema(&schema).ok()?;
                    if session.schema.is_none() {
                        session.set_schema(schema);
                    }
                    let initial_status = value
                        .get("status")
                        .and_then(serde_json::Value::as_str)
                        .and_then(canonical_plugin_connection_status)
                        .filter(|status| {
                            matches!(
                                *status,
                                "connecting" | "authenticating" | "connected" | "degraded"
                            )
                        });
                    Some(ConnectionLaunch::Workbench { initial_status })
                }
                "terminal" => {
                    let entry = session.definition.as_ref()?.terminal_entry.as_ref()?;
                    let path =
                        plugin_runtime::resolve_process_runtime_entry(&info.install_dir, entry)
                            .ok()?;
                    let arguments = serde::Deserialize::deserialize(value.get("args")?).ok()?;
                    Some(ConnectionLaunch::Local { path, arguments })
                }
                "sshTerminal"
                    if info
                        .config
                        .approved_capabilities
                        .iter()
                        .any(|c| c == "terminal.write") =>
                {
                    let (node, command) = ssh_terminal_command(value)?;
                    Some(ConnectionLaunch::Ssh { node, command })
                }
                _ => None,
            }
        })()
        .unwrap_or(ConnectionLaunch::Failed);
        Some((session.tab, session.profile_id.clone(), launch))
    }
}
