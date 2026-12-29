// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

mod dispatch;
mod et;
pub use dispatch::*;
pub(crate) use et::prepare_et_with_secrets;
pub use et::{PreparedEtConnect, SavedEtOpen, prepare_saved_et_open};

use gpui::Context;
use oxideterm_ble::BleAdapterGuard;
use oxideterm_connections::{
    ConnectionStore, ConnectionTerminalOptions, FtpPassiveMode, FtpProfile, FtpSecurity,
    RemoteDesktopProfile, SaveBleProfileRequest, SaveContainerProfileRequest,
    SaveFtpProfileRequest, SaveMoshProfileRequest, SaveRemoteDesktopProfileRequest,
    SaveSerialProfileRequest, SaveStandaloneSftpProfileRequest, SaveTelnetProfileRequest,
    SavedProxyHop, SavedUpstreamProxyAuth, SavedUpstreamProxyPolicy, SecretString,
    StandaloneSftpTransferMode,
};
use oxideterm_i18n::I18n;
use oxideterm_remote_desktop::{
    RemoteDesktopConnectionProfile, RemoteDesktopEndpoint, RemoteDesktopProtocol,
};
use oxideterm_session_adapter::{
    proxy_chain_config_from_saved_connection, ssh_config_from_saved_connection_with_auth,
    ssh_config_from_saved_connection_with_runtime_secrets,
};
use oxideterm_settings::PersistedSettings;
use oxideterm_ssh::{AuthMethod, SshConfig};
use oxideterm_terminal::{SerialSessionConfig, TelnetSessionConfig};
use std::time::Duration;
use zeroize::Zeroize;

use crate::{
    ble::{BleOpenRequest, BleStandaloneTarget, BleTraceTarget},
    configuration::{
        RuntimeSecretHandoff, save_request_from_form_with_existing_auth,
        save_request_from_form_with_proxy_hop_prefix, saved_upstream_proxy_policy_from_form,
    },
    conversion::*,
    entity::ConnectionFlowEntity,
    form_state::{
        ContainerFormLaunchMode, NewConnectionForm, NewConnectionSubmitAction, SshAuthTab,
        identity_agent_from_form, terminal_serial_line_ending_from_profile,
        terminal_serial_runtime_options_from_ble_form,
        terminal_serial_runtime_options_from_profile,
    },
    launch::{MoshConnectionOptions, SshConnectionIntent, SshTerminalConnectionOptions},
    profiles::*,
};

pub struct SavedPromptLaunch {
    pub origin: crate::form_state::TerminalLaunchOrigin,
    pub id: String,
    pub config: SshConfig,
    pub title: String,
    pub action: crate::SavedConnectionPromptAction,
    pub open_sftp: bool,
    pub auth_to_save: Option<crate::saved_auth::SavedAuthSaveTarget>,
    pub remaining_tunnels: std::collections::VecDeque<(String, Vec<String>)>,
}

pub struct SavedSshEdit {
    pub warning: Option<String>,
    pub id: String,
    pub reconnect_node: Option<oxideterm_ssh::NodeId>,
}

pub enum SavedSftpOpen {
    Load(std::sync::Arc<Option<u64>>),
    Existing {
        title: String,
        primary: (String, Option<String>),
        secondary: Option<(String, Option<String>)>,
    },
    Preflight(SshFormOpen),
}

impl ConnectionFlowEntity {
    pub fn prepare_saved_sftp_open(
        &mut self,
        id: &str,
        store: &ConnectionStore,
        existing: impl Fn(&str) -> bool,
        i18n: &I18n,
    ) -> Result<Option<SavedSftpOpen>, String> {
        let Some(profile) = store.get_standalone_sftp_profile(id) else {
            return Ok(None);
        };
        if store
            .validate_ssh_login_route(&profile.auth, &profile.proxy_chain)
            .is_err()
            || profile.secondary_endpoint.as_ref().is_some_and(|endpoint| {
                store
                    .validate_ssh_login_route(&endpoint.auth, &endpoint.proxy_chain)
                    .is_err()
            })
        {
            return Err(i18n.t("settings_view.ssh_login.unavailable"));
        }
        let secondary_id = format!("{id}:secondary");
        if existing(id)
            && (profile.transfer_mode != StandaloneSftpTransferMode::RemoteRemote
                || existing(&secondary_id))
        {
            let secondary = (profile.transfer_mode == StandaloneSftpTransferMode::RemoteRemote
                && existing(&secondary_id))
            .then(|| {
                (
                    secondary_id,
                    profile
                        .secondary_endpoint
                        .as_ref()
                        .and_then(|endpoint| endpoint.initial_remote_path.clone()),
                )
            });
            return Ok(Some(SavedSftpOpen::Existing {
                title: profile.name.clone(),
                primary: (id.to_owned(), profile.initial_remote_path.clone()),
                secondary,
            }));
        }
        if self
            .sftp_opens
            .get(id)
            .and_then(|open| open.ticket.upgrade())
            .is_some()
        {
            return Ok(None);
        }
        let ticket = std::sync::Arc::new(None);
        self.sftp_opens
            .retain(|_, open| open.ticket.strong_count() > 0);
        self.sftp_opens.insert(
            id.to_owned(),
            crate::entity::SftpOpen {
                ticket: std::sync::Arc::downgrade(&ticket),
                console: false,
                lifetime: Default::default(),
            },
        );
        Ok(Some(SavedSftpOpen::Load(ticket)))
    }

    pub fn request_sftp_console(&mut self, id: &str) {
        if let Some(open) = self.sftp_opens.get_mut(id) {
            open.console = true;
        }
    }

    pub fn finish_saved_sftp_open(
        &mut self,
        store: &ConnectionStore,
        settings: &PersistedSettings,
        id: &str,
        ticket: std::sync::Arc<Option<u64>>,
        secrets: oxideterm_connections::SavedStandaloneSftpProfileRuntimeSecrets,
        i18n: &I18n,
    ) -> Result<Option<SavedSftpOpen>, String> {
        if !self.accepts_sftp_open(&ticket, Some(id)) {
            return Ok(None);
        }
        let Some(profile) = store.get_standalone_sftp_profile(id) else {
            return Ok(None);
        };
        let (config, mut intent) = self
            .prepare_standalone_sftp_launch(store, settings, profile, secrets, None, None)
            .ok_or_else(|| i18n.t("sftp.standalone.missing_credentials"))?;
        if let crate::launch::SshConnectionIntent::StandaloneSftp { owner, .. } = &mut intent {
            *owner = ticket;
        }
        Ok(Some(SavedSftpOpen::Preflight((
            config,
            profile.name.clone(),
            intent,
        ))))
    }
}

impl ConnectionFlowEntity {
    pub fn default_submit_action(&self) -> NewConnectionSubmitAction {
        if self
            .form
            .form
            .as_ref()
            .is_some_and(|f| f.batch_edit.is_some())
        {
            return NewConnectionSubmitAction::Save;
        }
        if self.form.form.as_ref().is_some_and(|form| {
            form.standalone_connection_id.is_some()
                || form.discovery_origin.is_some()
                || form.ftp_login_prompt
        }) {
            NewConnectionSubmitAction::Connect
        } else {
            NewConnectionSubmitAction::SaveAndConnect
        }
    }

    fn plan_submission(
        &mut self,
        action: NewConnectionSubmitAction,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> Option<FormSubmission> {
        let plan = plan_form_submission(&mut self.form, action, i18n);
        cx.notify();
        plan
    }

    fn persist_ssh(
        &mut self,
        store: &mut ConnectionStore,
        runtime: &oxideterm_ssh::NodeRuntimeStore,
        prefix: anyhow::Result<Vec<crate::form_state::NewConnectionProxyHop>>,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> Option<SavedConnectionRuntimeHandoff> {
        let handoff = persist_ssh_form(self.form.form.as_mut()?, store, runtime, prefix, i18n);
        cx.notify();
        handoff
    }

    pub fn arm_reconnect_after_edit(
        &mut self,
        connection_id: &str,
        node_id: oxideterm_ssh::NodeId,
        cx: &mut Context<Self>,
    ) {
        if self.form.editing_saved_connection_id.as_deref() == Some(connection_id) {
            self.form
                .editing_saved_connection_connect_after_save_node_id = Some(node_id);
            cx.notify();
        }
    }

    pub fn begin_connection_form(
        &mut self,
        transport: crate::form_state::NewConnectionTransport,
        parent: Option<oxideterm_ssh::NodeId>,
        settings: &PersistedSettings,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) {
        use crate::NewConnectionField as Field;
        use crate::form_state::{
            NewConnectionTransport, NewConnectionUpstreamProxyPolicy, TELNET_DEFAULT_PORT_TEXT,
        };
        let mut form = NewConnectionForm::default();
        form.transport = transport;
        form.group = i18n.t("ssh.form.ungrouped");
        form.save_connection = settings.new_connection.save_connection;
        form.agent_available = detect_ssh_agent_available(&form.identity_agent);
        match transport {
            NewConnectionTransport::Serial => {
                form.focused_field = Field::SerialPortPath;
                form.field_focused = false;
            }
            NewConnectionTransport::Telnet => {
                form.upstream_proxy_policy = NewConnectionUpstreamProxyPolicy::Direct;
                form.port = TELNET_DEFAULT_PORT_TEXT.to_owned();
                form.focused_field = Field::Host;
                form.field_focused = false;
            }
            _ => {}
        }
        if parent.is_some() {
            form.auth_tab = SshAuthTab::Agent;
            form.focused_field = Field::Host;
            form.save_connection = false;
            form.username.clear();
        }
        self.form.replace_with_new_form(form);
        self.form.drill_down_parent_node_id = parent;
        cx.notify();
    }

    pub fn open_saved_form(
        &mut self,
        store: &ConnectionStore,
        id: &str,
        prompt: Option<crate::SavedConnectionPromptAction>,
        origin: crate::form_state::TerminalLaunchOrigin,
        error: Option<String>,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(connection) = store.get(id) else {
            return false;
        };
        let mut form = crate::configuration::form_from_saved_connection(connection, error);
        form.terminal_origin = origin;
        form.saved_identity = store.saved_ssh_identity(id);
        if prompt.is_some() {
            // Prompt answers belong to this attempt and must never change the shared owner.
            form.shared_credential_id = None;
            form.save_password = false;
        }
        crate::configuration::restore_legacy_jump_host_in_form(&mut form, connection, store);
        self.form.replace_with_new_form(form);
        self.form.editing_saved_connection_id = Some(id.to_owned());
        self.form.saved_connection_prompt_action = prompt;
        cx.notify();
        true
    }

    fn submit_saved_prompt(
        &mut self,
        store: &ConnectionStore,
        settings: &PersistedSettings,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> Option<SavedPromptLaunch> {
        use crate::SavedConnectionPromptAction::{Connect, Test, Tunnel};
        let action = self.form.saved_connection_prompt_action?;
        let id = self.form.editing_saved_connection_id.clone()?;
        let form = self.form.form.as_mut()?;
        let origin = form.terminal_origin;
        let open_sftp = form
            .sftp_on_connect_policy
            .resolve(settings.sftp.auto_open_on_connect);
        let connection = store.get(&id);
        if connection.is_some_and(|connection| {
            crate::profiles::saved_ssh_login_credential_missing(store, connection)
        }) {
            self.set_form_feedback(
                None,
                Some(i18n.t("settings_view.ssh_login.unavailable")),
                cx,
            );
            return None;
        }
        let auth_to_save = (form.save_password
            && action != Test
            && connection.is_some_and(|saved| saved.auth.shared_credential_id().is_none()))
        .then_some(connection)
        .flatten()
        .map(crate::saved_auth::SavedAuthSaveTarget::new);
        let handoff = if action == Test {
            RuntimeSecretHandoff::CopyForTest
        } else {
            RuntimeSecretHandoff::Move
        };
        let (mut config, title) = match build_ssh_config(form, store, settings, i18n, handoff) {
            Ok(value) => value,
            Err(message) => {
                self.set_form_feedback(None, Some(message), cx);
                return None;
            }
        };
        if let Some(connection) = connection {
            if config.proxy_command.is_none()
                && let Some(saved) = ssh_config_from_saved_connection_with_auth(
                    store,
                    settings,
                    connection,
                    Some(AuthMethod::Agent),
                )
                && saved.proxy_command.is_some()
            {
                // Supplying credentials must leave an imported ProxyCommand route in place.
                config.proxy_command = saved.proxy_command;
                config.proxy_chain = None;
                config.upstream_proxy = None;
            }
            if config.proxy_chain.is_none()
                && config.proxy_command.is_none()
                && let Some(chain) = proxy_chain_config_from_saved_connection(store, connection)
                && !chain.is_empty()
            {
                config.proxy_chain = Some(chain);
                config.strict_host_key_checking = true;
            }
            oxideterm_session_adapter::login::bind_shell_login(&mut config, connection, settings);
            config = config.bind_shared_login_route(store, connection);
        }
        let remaining_tunnels = match action {
            Tunnel => {
                let groups = std::mem::take(&mut self.form.tunnel_start_groups);
                self.clear_form_after_submit(cx);
                groups
            }
            Connect => {
                self.set_form_feedback(Some(true), Some(i18n.t("ssh.form.checking_host_key")), cx);
                Default::default()
            }
            Test => Default::default(),
        };
        Some(SavedPromptLaunch {
            origin,
            id,
            config,
            title,
            action,
            open_sftp,
            auth_to_save,
            remaining_tunnels,
        })
    }

    fn submit_ssh_edit(
        &mut self,
        store: &mut ConnectionStore,
        i18n: &I18n,
        duplicate: bool,
        cx: &mut Context<Self>,
    ) -> Option<SavedSshEdit> {
        let source = if duplicate {
            self.form.duplicating_saved_connection_id.as_ref()
        } else {
            self.form.editing_saved_connection_id.as_ref()
        }?
        .clone();
        let form = self.form.form.as_mut()?;
        if !duplicate && store.get(&source).is_none() {
            return None;
        }
        let expected = (!duplicate).then_some(form.saved_identity).flatten();
        let (actions, warning) = if duplicate {
            (None, None)
        } else {
            match form.login_editor.save(i18n) {
                Ok((plan, warning)) => (Some(plan), warning),
                Err(message) => {
                    self.set_form_feedback(None, Some(message), cx);
                    return None;
                }
            }
        };
        match prepare_ssh_profile_update(form, store, &source, duplicate, i18n)
            .and_then(|request| store.upsert_profile_with_login_actions(request, expected, actions))
        {
            Ok(saved) => {
                let reconnect_node = self
                    .form
                    .editing_saved_connection_connect_after_save_node_id
                    .take();
                self.clear_form_after_submit(cx);
                Some(SavedSshEdit {
                    warning,
                    id: saved.id,
                    reconnect_node,
                })
            }
            Err(error) => {
                self.set_form_feedback(None, Some(error.to_string()), cx);
                None
            }
        }
    }

    fn launch_persisted_ssh_form(
        &mut self,
        store: &ConnectionStore,
        settings: &PersistedSettings,
        i18n: &I18n,
        handoff: SavedConnectionRuntimeHandoff,
        parent: Option<(oxideterm_ssh::NodeId, usize)>,
        cx: &mut Context<Self>,
    ) -> Result<SshFormOpen, String> {
        let missing = || i18n.t("modals.new_connection.save_failed");
        let connection = store.get(&handoff.connection_id).ok_or_else(missing)?;
        let mut config = ssh_config_from_saved_connection_with_runtime_secrets(
            store,
            settings,
            connection,
            handoff.secrets,
            handoff.auth_override,
        )
        .ok_or_else(missing)?;
        let origin = self
            .form
            .form
            .as_ref()
            .map(|f| f.terminal_origin)
            .unwrap_or_default();
        let intent = if let Some((parent_id, prefix_count)) = parent {
            if prefix_count > 0 {
                let chain = config
                    .proxy_chain
                    .as_mut()
                    .filter(|chain| chain.len() >= prefix_count)
                    .ok_or_else(missing)?;
                // The live ancestors already own the persisted prefix.
                chain.drain(..prefix_count);
                if chain.is_empty() {
                    config.proxy_chain = None;
                }
            }
            SshConnectionIntent::DrillDown {
                parent_id,
                saved_prefix_count: prefix_count,
                saved_connection_id: Some(connection.id.clone()),
                terminal_options: SshTerminalConnectionOptions {
                    preflight_attempt_id: None,
                    origin,
                    terminal: connection.options.ssh_terminal(),
                    dedicated_new_terminal_connection: connection
                        .options
                        .dedicated_new_terminal_connection,
                    sftp_on_connect_policy: connection.options.sftp_on_connect_policy(),
                    ssh_tools: connection.options.ssh_tools,
                    ssh_channel_strategy: connection.options.ssh_channel_strategy,
                },
            }
        } else {
            SshConnectionIntent::ConnectSaved {
                preflight_attempt_id: None,
                origin,
                id: connection.id.clone(),
                auth_save_target: None,
                open_sftp_on_connect: connection
                    .options
                    .resolves_open_sftp_on_connect(settings.sftp.auto_open_on_connect),
            }
        };
        if let Some(form) = self.form.form.as_mut() {
            form.save_connection = false;
        }
        cx.notify();
        Ok((config, connection.name.clone(), intent))
    }
}

pub struct ProfileSubmission<T> {
    pub open: Option<T>,
    pub persisted: bool,
}

pub struct SerialFormOpen {
    pub config: SerialSessionConfig,
    pub title: String,
    pub terminal: ConnectionTerminalOptions,
    pub edited_profile: Option<SaveSerialProfileRequest>,
}

pub struct TelnetFormOpen {
    pub config: TelnetSessionConfig,
    pub proxy: SavedUpstreamProxyPolicy,
    pub terminal: ConnectionTerminalOptions,
    pub profile_id: Option<String>,
    pub edited_profile: Option<SaveTelnetProfileRequest>,
}

/// Launch payload for container exec opened from the connection form.
pub struct ContainerOpenRequest {
    pub config: oxideterm_docker::ContainerConnectionConfig,
    pub terminal_options: ConnectionTerminalOptions,
}

pub struct DesktopFormOpen {
    pub profile: RemoteDesktopConnectionProfile,
    pub password: Option<SecretString>,
    pub gateway: Option<String>,
    pub reconnect_id: Option<String>,
}

pub type SshFormOpen = (SshConfig, String, SshConnectionIntent);

impl ConnectionFlowEntity {
    fn profile_error(
        &mut self,
        i18n: &I18n,
        key: &str,
        error: impl std::fmt::Display,
        cx: &mut Context<Self>,
    ) {
        self.set_form_feedback(Some(false), Some(format!("{}: {error}", i18n.t(key))), cx);
    }

    fn finish_profile_save<T>(
        &mut self,
        action: NewConnectionSubmitAction,
        persisted: bool,
        open: impl FnOnce() -> T,
        cx: &mut Context<Self>,
    ) -> ProfileSubmission<T> {
        if action == NewConnectionSubmitAction::Save {
            self.clear_form_after_submit(cx);
            ProfileSubmission {
                open: None,
                persisted,
            }
        } else {
            ProfileSubmission {
                open: Some(open()),
                persisted,
            }
        }
    }

    fn submit_serial(
        &mut self,
        store: &mut ConnectionStore,
        i18n: &I18n,
        action: NewConnectionSubmitAction,
        cx: &mut Context<Self>,
    ) -> Option<ProfileSubmission<SerialFormOpen>> {
        let prepared = prepare_serial_form(self.form.form.as_mut()?, store, i18n, action);
        cx.notify();
        let (config, title, terminal, mut edited_profile) = prepared?;
        let mut persisted = false;
        if action != NewConnectionSubmitAction::Connect
            && let Some(request) = edited_profile.take()
        {
            if let Err(error) = store.upsert_serial_profile(request) {
                self.profile_error(i18n, "modals.new_connection.serial_save_failed", error, cx);
                return None;
            }
            persisted = true;
        }
        Some(self.finish_profile_save(
            action,
            persisted,
            || SerialFormOpen {
                config,
                title,
                terminal,
                edited_profile,
            },
            cx,
        ))
    }

    fn submit_telnet(
        &mut self,
        store: &mut ConnectionStore,
        i18n: &I18n,
        action: NewConnectionSubmitAction,
        cx: &mut Context<Self>,
    ) -> Option<ProfileSubmission<TelnetFormOpen>> {
        let prepared = prepare_telnet_form(self.form.form.as_mut()?, store, i18n, action);
        cx.notify();
        let (config, proxy, terminal, mut edited_profile) = prepared?;
        let mut profile_id = None;
        if action != NewConnectionSubmitAction::Connect
            && let Some(request) = edited_profile.take()
        {
            match store.upsert_telnet_profile(request) {
                Ok(profile) => profile_id = Some(profile.id),
                Err(error) => {
                    self.profile_error(i18n, "modals.new_connection.telnet_save_failed", error, cx);
                    return None;
                }
            }
        }
        Some(self.finish_profile_save(
            action,
            profile_id.is_some(),
            || TelnetFormOpen {
                config,
                proxy,
                terminal,
                profile_id,
                edited_profile,
            },
            cx,
        ))
    }

    fn submit_ble(
        &mut self,
        store: &mut ConnectionStore,
        i18n: &I18n,
        action: NewConnectionSubmitAction,
        cx: &mut Context<Self>,
    ) -> Option<ProfileSubmission<BleOpenRequest>> {
        let prepared = prepare_ble_form(self.form.form.as_mut()?, store, i18n, action);
        cx.notify();
        let (open, request) = prepared?;
        let mut profile_id = None;
        if action != NewConnectionSubmitAction::Connect
            && let Some(request) = request
        {
            match store.upsert_ble_profile(request) {
                Ok(profile) => profile_id = Some(profile.id),
                Err(error) => {
                    self.profile_error(i18n, "modals.new_connection.ble_save_failed", error, cx);
                    return None;
                }
            }
        }
        Some(self.finish_profile_save(
            action,
            profile_id.is_some(),
            || BleOpenRequest {
                target: BleTraceTarget {
                    node_id: format!(
                            "ble-form:{}",
                            open.device_mac
                                .as_deref()
                                .or(open.device_name.as_deref())
                                .unwrap_or("")
                        ),
                    label: open.label,
                    endpoint: open.device_name.clone().or_else(|| open.device_mac.clone()),
                },
                adapter_guard: open.adapter_guard,
                selected_device: open.selected_device,
                adapter_mac: open.adapter_mac,
                device_mac: open.device_mac,
                device_name: open.device_name,
                platform_identifier: open.platform_identifier,
                service_uuid: open.service_uuid,
                title: open.title,
                terminal_options: open.terminal_options,
                runtime_options: open.runtime_options,
                mtu: open.mtu,
                write_without_response: open.write_without_response,
                pre_connect_command: open.pre_connect_command,
                profile_id,
                form_id: Some(open.form_id),
                standalone: BleStandaloneTarget::New,
            },
            cx,
        ))
    }

    /// Container profiles address the container by name, so they persist
    /// safely; Connect keeps opening directly, Save/SaveAndConnect upsert the
    /// profile first. Open-time resolution of the current container id happens
    /// in the app layer.
    fn submit_container(
        &mut self,
        store: &mut ConnectionStore,
        i18n: &I18n,
        action: NewConnectionSubmitAction,
        cx: &mut Context<Self>,
    ) -> Option<ConnectionSubmission> {
        // Command mode runs through a shell, so an empty line would silently
        // open an interactive shell under a launch identity the profile never
        // recorded; block it instead of opening something else.
        let command_required = {
            let form = self.form.form.as_ref()?;
            form.container.launch_mode == ContainerFormLaunchMode::Command
                && form.container.custom_command.trim().is_empty()
        };
        if command_required {
            self.form.form.as_mut()?.error =
                Some(i18n.t("modals.new_connection.container_command_required"));
            cx.notify();
            return None;
        }
        let form = self.form.form.as_ref()?;
        let shell = form.container.shell.trim();
        let command = form.container.custom_command.trim();
        let debug_image = form.container.debug_image.trim();
        let exec_user = form.container.exec_user.trim();
        let exec_workdir = form.container.exec_workdir.trim();
        let user = (!exec_user.is_empty()).then(|| exec_user.to_string());
        let working_dir = (!exec_workdir.is_empty()).then(|| exec_workdir.to_string());
        let launch = match form.container.launch_mode {
            ContainerFormLaunchMode::Shell => oxideterm_docker::ContainerLaunchMode::Shell {
                shell: (!shell.is_empty()).then(|| shell.to_string()),
            },
            ContainerFormLaunchMode::Command => oxideterm_docker::ContainerLaunchMode::Command {
                command: command.to_string(),
            },
            ContainerFormLaunchMode::Attach => oxideterm_docker::ContainerLaunchMode::Attach,
            ContainerFormLaunchMode::Logs => oxideterm_docker::ContainerLaunchMode::Logs,
            ContainerFormLaunchMode::Files => oxideterm_docker::ContainerLaunchMode::Files,
            ContainerFormLaunchMode::Debug => oxideterm_docker::ContainerLaunchMode::Debug {
                image: (!debug_image.is_empty()).then(|| debug_image.to_string()),
            },
        };
        let pod_container = form.container.pod_container.clone();
        // Owned copy of the selected row. It is the launch target, and a
        // profile edit whose container vanished keeps its stored address while
        // still saving the metadata.
        let selection = form
            .container
            .selected_container_index
            .and_then(|index| form.container.containers.get(index))
            .map(|entry| {
                // Tab title: "<engine> <namespace>/<pod>" gains the pod
                // container name whenever the launch targets one explicitly, so
                // multi-container pods stay distinguishable in the session list.
                let mut label = format!("{} {}", entry.engine.label, entry.display_label());
                if let Some(pod_container) = &pod_container {
                    label.push_str(&format!(" ({pod_container})"));
                }
                (
                    entry.launch_target(),
                    entry.id.clone(),
                    entry.name.clone(),
                    entry.namespace.clone(),
                    label,
                )
            });
        let profile_id = form.container.profile_id.clone();
        let requested_name = form.serial_profile_name.trim().to_string();
        let group = serial_profile_group_from_form(&form.group, i18n);
        let notes = saved_profile_notes(&form.notes);
        let icon = asset_icon_from_form(&form.icon);
        let color = asset_color_from_form(&form.color);
        let icon_background_color = asset_color_from_form(&form.icon_background_color);
        let terminal_options = form.terminal.clone();
        // Only a live row can open a terminal; without one the form may still
        // save metadata for an existing profile.
        if selection.is_none() && action != NewConnectionSubmitAction::Save {
            self.form.form.as_mut()?.error =
                Some(i18n.t("modals.new_connection.container_select_required"));
            cx.notify();
            return None;
        }
        // Editing always updates the persisted asset; a fresh form persists
        // only when the user explicitly chose Save or SaveAndConnect.
        let should_save_profile =
            profile_id.is_some() || action != NewConnectionSubmitAction::Connect;
        // A direct Connect from a fresh form saves nothing; reporting it as
        // persisted would trigger a pointless cloud-sync dirty refresh.
        let mut saved = false;
        if should_save_profile {
            let (engine, container_name, namespace, stored_pod_container) = match &selection {
                Some((engine, _, container_name, namespace, _)) => (
                    engine.clone(),
                    container_name.clone(),
                    namespace.clone(),
                    pod_container.clone(),
                ),
                None => {
                    let id = profile_id.as_deref()?;
                    let profile = store
                        .container_profiles()
                        .iter()
                        .find(|profile| profile.id.as_str() == id)?;
                    (
                        profile.engine.clone(),
                        profile.container_name.clone(),
                        profile.namespace.clone(),
                        profile.pod_container.clone(),
                    )
                }
            };
            let is_docker_engine =
                matches!(engine, oxideterm_docker::EngineTarget::DockerSocket { .. });
            let request = SaveContainerProfileRequest {
                id: profile_id,
                name: if requested_name.is_empty() {
                    selection
                        .as_ref()
                        .map(|(_, _, _, _, label)| label.clone())
                        .unwrap_or_else(|| container_name.clone())
                } else {
                    requested_name
                },
                group,
                notes,
                icon,
                color,
                icon_background_color,
                engine,
                container_name,
                namespace,
                pod_container: stored_pod_container,
                user: is_docker_engine.then(|| user.clone()).flatten(),
                working_dir: is_docker_engine.then(|| working_dir.clone()).flatten(),
                launch: launch.clone(),
                terminal: terminal_options.clone(),
            };
            match store.upsert_container_profile(request) {
                Ok(profile) => {
                    let saved_profile_id = profile.id;
                    saved = true;
                    self.form.form.as_mut()?.container.profile_id = Some(saved_profile_id);
                }
                Err(error) => {
                    self.profile_error(
                        i18n,
                        "modals.new_connection.container_save_failed",
                        error,
                        cx,
                    );
                    return None;
                }
            }
        }
        if action == NewConnectionSubmitAction::Save {
            self.clear_form_after_submit(cx);
            return Some(ConnectionSubmission {
                persisted: saved,
                warning: None,
                effect: None,
            });
        }
        // The no-selection path returned above unless the action was Save,
        // which has already cleared the form.
        let Some((engine, container_id, _, namespace, label)) = selection else {
            return None;
        };
        let is_docker_engine =
            matches!(engine, oxideterm_docker::EngineTarget::DockerSocket { .. });
        let open = ContainerOpenRequest {
            config: oxideterm_docker::ContainerConnectionConfig {
                engine,
                container_id,
                // Tab titles and the session list name the terminal as
                // "<engine> <container>" so multiple engines stay unambiguous.
                label,
                namespace,
                pod_container,
                user: is_docker_engine.then_some(user).flatten(),
                working_dir: is_docker_engine.then_some(working_dir).flatten(),
                term_type: terminal_options.term_type.clone(),
                launch,
            },
            terminal_options,
        };
        self.clear_form_after_submit(cx);
        Some(ConnectionSubmission {
            persisted: saved,
            warning: None,
            effect: Some(crate::submission::ConnectionSubmissionEffect::Container(
                open,
            )),
        })
    }

    fn submit_mosh(
        &mut self,
        store: &mut ConnectionStore,
        i18n: &I18n,
        action: NewConnectionSubmitAction,
        cx: &mut Context<Self>,
    ) -> Option<ProfileSubmission<PreparedMoshConnect>> {
        let prepared = prepare_mosh_form(self.form.form.as_mut()?, store, i18n, action);
        cx.notify();
        let (direct, request, auth_override) = prepared?;
        if let Some(open) = direct {
            return Some(ProfileSubmission {
                open: Some(open),
                persisted: false,
            });
        }
        let (profile, secrets) = match store.upsert_mosh_profile_with_runtime_secrets(request?) {
            Ok(saved) => saved,
            Err(error) => {
                self.profile_error(i18n, "mosh.form.save_failed", error, cx);
                return None;
            }
        };
        if action == NewConnectionSubmitAction::Save {
            self.clear_form_after_submit(cx);
            return Some(ProfileSubmission {
                open: None,
                persisted: true,
            });
        }
        let Some(config) = runtime_mosh_config_from_saved(store, &profile, secrets, auth_override)
        else {
            self.set_form_feedback(
                Some(false),
                Some(i18n.t("mosh.form.missing_credentials")),
                cx,
            );
            return Some(ProfileSubmission {
                open: None,
                persisted: true,
            });
        };
        self.set_form_feedback(None, Some(i18n.t("ssh.form.checking_host_key")), cx);
        let options = mosh_options_from_profile(&profile);
        Some(ProfileSubmission {
            open: Some(PreparedMoshConnect {
                config,
                title: profile.name,
                options,
            }),
            persisted: true,
        })
    }

    fn submit_saved_sftp(
        &mut self,
        store: &mut ConnectionStore,
        settings: &PersistedSettings,
        i18n: &I18n,
        action: NewConnectionSubmitAction,
        cx: &mut Context<Self>,
    ) -> Option<ProfileSubmission<SshFormOpen>> {
        let prepared = prepare_standalone_sftp_form(self.form.form.as_mut()?, store, i18n, action);
        cx.notify();
        let (request, auth, secondary_auth) = prepared?;
        let (profile, secrets) =
            match store.upsert_standalone_sftp_profile_with_runtime_secrets(request) {
                Ok(saved) => saved,
                Err(error) => {
                    self.profile_error(i18n, "sftp.standalone.save_failed", error, cx);
                    return None;
                }
            };
        if action == NewConnectionSubmitAction::Save {
            self.clear_form_after_submit(cx);
            return Some(ProfileSubmission {
                open: None,
                persisted: true,
            });
        }
        let open = self
            .prepare_standalone_sftp_launch(
                store,
                settings,
                &profile,
                secrets,
                auth,
                secondary_auth,
            )
            .map(|(config, intent)| (config, profile.name, intent));
        if open.is_none() {
            self.set_form_feedback(
                Some(false),
                Some(i18n.t("sftp.standalone.missing_credentials")),
                cx,
            );
        }
        Some(ProfileSubmission {
            open,
            persisted: true,
        })
    }

    fn submit_desktop(
        &mut self,
        store: &mut ConnectionStore,
        settings: &PersistedSettings,
        i18n: &I18n,
        action: NewConnectionSubmitAction,
        reconnect_profile: Option<&RemoteDesktopProfile>,
        cx: &mut Context<Self>,
    ) -> Option<ProfileSubmission<DesktopFormOpen>> {
        let form = self.form.form.as_mut()?;
        let reconnect_id = form.standalone_connection_id.clone();
        let prepared =
            prepare_remote_desktop_form(form, store, i18n, action, settings, reconnect_profile);
        cx.notify();
        let (mut profile, request, mut password, gateway) = prepared?;
        let mut persisted = false;
        if let Some(request) = request {
            match store.upsert_remote_desktop_profile(request) {
                Ok(saved) => {
                    profile.id = saved.id;
                    profile.label = saved.name;
                    profile.credential_ref = saved.credential_ref;
                    persisted = true;
                }
                Err(error) => {
                    self.profile_error(
                        i18n,
                        "modals.new_connection.remote_desktop_save_failed",
                        error,
                        cx,
                    );
                    return None;
                }
            }
            if action != NewConnectionSubmitAction::Save && password.is_none() {
                match store.get_remote_desktop_credential(&profile.id) {
                    Ok(credential) => password = credential,
                    Err(error) => {
                        self.profile_error(
                            i18n,
                            "sessionManager.remote_desktop_profiles.open_failed",
                            error,
                            cx,
                        );
                        return Some(ProfileSubmission {
                            open: None,
                            persisted,
                        });
                    }
                }
            }
        }
        self.clear_form_after_submit(cx);
        Some(ProfileSubmission {
            open: (action != NewConnectionSubmitAction::Save).then(|| DesktopFormOpen {
                profile,
                password,
                gateway,
                reconnect_id,
            }),
            persisted,
        })
    }
}

/// Carries credentials to exactly one launch after the protected-store transaction.
struct SavedConnectionRuntimeHandoff {
    warning: Option<String>,
    pub connection_id: String,
    pub secrets: oxideterm_connections::SavedConnectionRuntimeSecrets,
    pub auth_override: Option<AuthMethod>,
}

fn persist_ssh_form(
    form: &mut NewConnectionForm,
    store: &mut ConnectionStore,
    runtime: &oxideterm_ssh::NodeRuntimeStore,
    prefix: anyhow::Result<Vec<crate::NewConnectionProxyHop>>,
    i18n: &I18n,
) -> Option<SavedConnectionRuntimeHandoff> {
    let fallback_name = if form.name.trim().is_empty() {
        let (host, user) = (form.host.trim(), form.username.trim());
        if host.is_empty() || user.is_empty() {
            None
        } else {
            Some(format!("{user}@{host}"))
        }
    } else {
        Some(form.name.trim().to_owned())
    };
    if let Some(name) = fallback_name {
        form.name = if store
            .connections()
            .iter()
            .any(|record| record.name.trim().eq_ignore_ascii_case(&name))
        {
            crate::configuration::duplicate_connection_template_name(
                &name,
                store
                    .connections()
                    .iter()
                    .map(|record| record.name.as_str()),
            )
        } else {
            name
        };
    }

    let (login_actions, warning) = if form.discovery_origin.is_none() {
        match form.login_editor.save(i18n) {
            Ok((plan, warning)) => (Some(plan), warning),
            Err(message) => {
                form.error = Some(message);
                return None;
            }
        }
    } else {
        (None, None)
    };
    let request = (|| {
        let mut prefix = prefix?;
        let copies = saved_proxy_hop_auth_copies(
            store,
            &form.proxy_hops,
            &i18n.t("sessions.saved_next_hop.missing_credentials"),
        )?;
        let prefix_len = prefix.len();
        let mut request = save_request_from_form_with_proxy_hop_prefix(form, &mut prefix, None)?;
        apply_saved_proxy_hop_auth_copies(&mut request, prefix_len, copies);
        Ok::<_, anyhow::Error>(request)
    })();
    let request = match request {
        Ok(request) => request,
        Err(error) => {
            form.error = Some(error.to_string());
            return None;
        }
    };
    let auth_override = (form.shared_credential_id.is_none()
        && form.auth_tab == SshAuthTab::Password
        && !form.save_password)
        .then(|| {
            if form.empty_password {
                form.password.zeroize();
                AuthMethod::password("")
            } else if form.password.is_empty() {
                AuthMethod::password_prompt()
            } else {
                AuthMethod::password_secret(take_zeroizing_secret(&mut form.password))
            }
        });
    // A draft may outlive the node, or be edited to connect to another endpoint.
    let source = form.host_tool_source_node.as_ref().and_then(|node| {
        let live = runtime.metadata_snapshot(node)?;
        if live.host != request.host
            || live.port != request.port
            || live.username != request.username
        {
            return None;
        }
        let (owner, overrides) = runtime.host_tool_preferences(node)?;
        owner.is_none().then_some((node, overrides))
    });
    let saved = match source {
        Some((node, overrides)) => store
            .save_temporary_ssh_profile_with_login_actions(request, overrides, login_actions)
            .map(|saved| {
                runtime.sync_host_tool_profile(node, store.get(&saved.0.id));
                saved
            }),
        None => store.upsert_with_runtime_secrets_and_login_actions(request, login_actions),
    };
    match saved {
        Ok((connection, secrets)) => Some(SavedConnectionRuntimeHandoff {
            warning,
            connection_id: connection.id,
            secrets,
            auth_override,
        }),
        Err(error) => {
            form.error = Some(format!(
                "{}: {error}",
                i18n.t("modals.new_connection.save_failed")
            ));
            None
        }
    }
}

#[test]
fn ssh_login_text_warns_without_blocking_save_and_preserves_unedited_literal_steps() {
    use crate::login_actions::{LoginEditor, empty_step};
    use oxideterm_connections::LoginStep;
    use oxideterm_session_adapter::login::compile_steps;
    use oxideterm_ssh::{
        NodeId, NodeRouter, SshConnectionRegistry,
        login::{PromptMatch, PromptMatcher, Reply},
    };

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("connections.json");
    let mut store = ConnectionStore::load(&path).unwrap();
    let router = NodeRouter::new(SshConnectionRegistry::default());
    let node = NodeId::new("menu");
    let i18n = I18n::new(oxideterm_i18n::Locale::En);
    router.upsert_node(
        node.clone(),
        SshConfig {
            host: "menu.test".into(),
            username: "ops".into(),
            auth: AuthMethod::Agent,
            ..Default::default()
        },
    );
    let mut form = form_for_runtime_node(&router, &node, "Menu", true, &i18n).unwrap();
    let editor = &mut form.login_editor;
    editor.enabled = true;
    let step = editor.current_mut();
    step.expect = r"Pick (?P<id>\d+)>".into();
    step.regex = true;
    step.text = "${id} ${1} ${HOME} ${prev.id} ${HOME} $HOME $1 100$".into();
    editor.steps.push(
        LoginStep {
            expect: "Ready>".into(),
            text: "${match}".into(),
            enter: true,
            ..Default::default()
        }
        .into(),
    );
    let mut enter = empty_step();
    enter.expect = "Continue>".into();
    editor.steps.push(enter);

    let saved = persist_ssh_form(
        &mut form,
        &mut store,
        &router.runtime_store(),
        Ok(Vec::new()),
        &i18n,
    )
    .unwrap();
    let warning = saved.warning.unwrap();
    assert_eq!(
        warning,
        i18n.t("settings_view.terminal.triggers.literal_variables")
            .replace("{{variables}}", "${HOME}, ${prev.id}")
    );
    let store = ConnectionStore::load_read_only(&path).unwrap();
    let profile = store.get(&saved.connection_id).unwrap();
    let actions = profile.options.login_actions.as_ref().unwrap();
    let steps = compile_steps(actions, &[]).unwrap_or_else(|_| panic!("saved plan must compile"));
    assert!(
        matches!(PromptMatcher::default().observe(&steps[0], "Pick 42>"),
        PromptMatch::Replaced(Some(text)) if text.as_str() == "42 42 ${HOME} ${prev.id} ${HOME} $HOME $1 100$")
    );
    assert!(matches!(steps[1].reply(), Reply::Text(text) if text.as_str() == "${match}"));
    let Reply::Text(enter) = steps[2].reply() else {
        panic!("expected a plain reply")
    };
    let encoder = oxideterm_terminal::RawTerminalInputEncoder::new(
        oxideterm_terminal::TerminalEncoding::Utf8,
    );
    assert_eq!(steps[2].encode(encoder, enter).as_slice(), b"\r");

    let mut edited = LoginEditor::from_saved(profile);
    edited.steps[0].text = "$HOME $1 100$".into();
    edited.steps[1].text = "value=${match}".into();
    let (actions, warning) = edited.save(&i18n).unwrap();
    assert_eq!(warning, None);
    let steps = compile_steps(&actions, &[]).unwrap_or_else(|_| panic!("saved plan must compile"));
    assert!(
        matches!(PromptMatcher::default().observe(&steps[1], "Ready>"),
        PromptMatch::Replaced(Some(text)) if text.as_str() == "value=Ready>")
    );
}

#[test]
fn saving_a_temporary_node_binds_host_tool_overrides_only_to_its_new_profile() {
    use oxideterm_settings::{HostToolChange, HostToolId};
    use oxideterm_ssh::{NodeId, NodeRouter, SshConnectionRegistry};

    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("connections.json");
    let mut store = ConnectionStore::load(&path).unwrap();
    let router = NodeRouter::new(SshConnectionRegistry::default());
    let runtime = router.runtime_store();
    let node = NodeId::new("temporary");
    let i18n = I18n::default();
    let mut config = SshConfig {
        host: "compile.test".into(),
        username: "ops".into(),
        auth: AuthMethod::Agent,
        ..Default::default()
    };
    config
        .host_tool_preferences
        .1
        .set(HostToolId::Gpu, HostToolChange::Enabled(Some(false)))
        .unwrap();
    router.upsert_node(node.clone(), config);
    let mut changed = form_for_runtime_node(&router, &node, "Different", true, &i18n).unwrap();
    changed.host = "other.test".into();
    let other =
        persist_ssh_form(&mut changed, &mut store, &runtime, Ok(Vec::new()), &i18n).unwrap();
    assert!(
        store
            .get(&other.connection_id)
            .unwrap()
            .options
            .host_tool_overrides
            .is_empty()
    );
    assert!(runtime.host_tool_preferences(&node).unwrap().0.is_none());

    let mut form = form_for_runtime_node(&router, &node, "Build", true, &i18n).unwrap();
    let saved = persist_ssh_form(&mut form, &mut store, &runtime, Ok(Vec::new()), &i18n).unwrap();
    let (owner, _) = runtime.host_tool_preferences(&node).unwrap();
    assert_eq!(owner.as_deref(), Some(saved.connection_id.as_str()));
    store
        .rename_connection(&saved.connection_id, "Renamed".into())
        .unwrap();
    let reloaded = ConnectionStore::load_read_only(&path).unwrap();
    let profile = reloaded.get(&saved.connection_id).unwrap();
    assert_eq!(profile.name, "Renamed");
    assert_eq!(
        profile
            .options
            .host_tool_overrides
            .get(HostToolId::Gpu)
            .enabled,
        Some(false)
    );
}

pub fn prepare_ssh_profile_update(
    form: &mut NewConnectionForm,
    store: &ConnectionStore,
    source_id: &str,
    duplicate: bool,
    i18n: &I18n,
) -> anyhow::Result<oxideterm_connections::SaveConnectionWithSftpPolicy> {
    let source = store
        .get(source_id)
        .ok_or_else(|| anyhow::anyhow!("Source connection is no longer available"))?;
    let missing_credentials = i18n.t("sessions.saved_next_hop.missing_credentials");
    let copies = saved_proxy_hop_auth_copies(store, &form.proxy_hops, &missing_credentials)?;
    let edit_sources = form
        .proxy_hops
        .iter()
        .map(|hop| EditedProxyHopSource {
            persisted_proxy_hop_index: hop.persisted_proxy_hop_index,
            has_explicit_secret_draft: hop.has_explicit_secret_draft(),
        })
        .collect();
    let mut request = crate::configuration::save_request_from_form_with_existing_auth(
        form,
        (!duplicate).then(|| source_id.to_owned()),
        Some(&source.auth),
    )?;
    preserve_edited_proxy_hop_auth(
        &mut request.proxy_chain,
        &source.proxy_chain,
        edit_sources,
        copies,
        &missing_credentials,
    )?;
    if duplicate {
        request.auth = auth_for_duplicate_owner(store, request.auth)?;
        for hop in &mut request.proxy_chain {
            hop.auth = auth_for_duplicate_owner(
                store,
                std::mem::replace(&mut hop.auth, oxideterm_connections::SavedAuth::Agent),
            )?;
        }
        request.upstream_proxy = upstream_proxy_for_duplicate_owner(store, request.upstream_proxy)?;
        if request.proxy_command.is_some()
            && let Some(command) = source.proxy_command.as_ref()
        {
            request.proxy_command = Some(oxideterm_connections::SavedProxyCommand {
                keychain_id: None,
                plaintext_command: Some(store.get_saved_proxy_command(command)?),
            });
        }
    }
    Ok(request)
}

pub struct PreparedMoshConnect {
    pub config: SshConfig,
    pub title: String,
    pub options: MoshConnectionOptions,
}

pub enum SavedMoshOpen {
    Missing,
    UnavailableCredential,
    SupplyCredentials(NewConnectionForm),
    Connect(PreparedMoshConnect),
}

pub fn prepare_saved_mosh_open(
    store: &ConnectionStore,
    id: &str,
    attempt: Option<String>,
    reconnect_id: Option<String>,
    i18n: &I18n,
) -> SavedMoshOpen {
    prepare_mosh_with_secrets(
        store,
        id,
        attempt,
        reconnect_id,
        i18n,
        store.load_mosh_profile_runtime_secrets(id),
    )
}

pub(crate) fn prepare_mosh_with_secrets(
    store: &ConnectionStore,
    id: &str,
    attempt: Option<String>,
    reconnect_id: Option<String>,
    i18n: &I18n,
    load: anyhow::Result<oxideterm_connections::SavedMoshProfileRuntimeSecrets>,
) -> SavedMoshOpen {
    use crate::NewConnectionField as Field;
    let Some(profile) = store.get_mosh_profile(id) else {
        return SavedMoshOpen::Missing;
    };
    if store
        .validate_ssh_login_route(&profile.auth, &profile.proxy_chain)
        .is_err()
    {
        return SavedMoshOpen::UnavailableCredential;
    }
    let load_failed = load.is_err();
    match load
        .ok()
        .and_then(|secrets| runtime_mosh_config_from_saved(store, profile, secrets, None))
    {
        Some(config) => {
            let mut options = mosh_options_from_profile(profile);
            options.runtime_connection_attempt_id = attempt;
            SavedMoshOpen::Connect(PreparedMoshConnect {
                config,
                title: profile.name.clone(),
                options,
            })
        }
        None => {
            let mut draft =
                crate::form_state::form_from_mosh_profile(profile, i18n.t("ssh.form.ungrouped"));
            draft.saved_identity = oxideterm_connections::SavedSshIdentity::mosh_route(profile);
            draft.standalone_connection_id = reconnect_id;
            draft.error = Some(i18n.t("sessionManager.mosh_profiles.missing_credentials"));
            // Store-load failure can involve any protected hop; otherwise point at the primary auth field.
            draft.focused_field = if load_failed {
                Field::Name
            } else {
                match draft.auth_tab {
                    SshAuthTab::Password => Field::Password,
                    SshAuthTab::DefaultKey
                    | SshAuthTab::SshKey
                    | SshAuthTab::ManagedKey
                    | SshAuthTab::Certificate => Field::Passphrase,
                    SshAuthTab::Agent | SshAuthTab::TwoFactor => Field::Name,
                }
            };
            draft.field_focused = false;
            SavedMoshOpen::SupplyCredentials(draft)
        }
    }
}

enum FormSubmission {
    Ftp,
    LocalTerminal,
    Sqlite,
    Serial,
    Telnet,
    Container,
    Ble,
    Mosh,
    Et,
    StandaloneSftp,
    RemoteDesktop,
    WslGraphics,
    SavedAuthentication,
    Edit,
    Duplicate,
    Connect(crate::launch::SshConnectionIntent),
    Save {
        parent: Option<oxideterm_ssh::NodeId>,
        connect: bool,
    },
}

fn plan_form_submission(
    state: &mut crate::ConnectionFormState,
    action: NewConnectionSubmitAction,
    i18n: &I18n,
) -> Option<FormSubmission> {
    use crate::{
        form_state::{
            NewConnectionFormMode, NewConnectionTransport, connection_timeout_drafts_valid,
        },
        launch::{SshConnectionIntent, SshTerminalConnectionOptions},
    };
    let mode = state.mode();
    let parent = state.drill_down_parent_node_id.clone();
    let form = state.form.as_mut()?;
    let transport = form.transport;
    if matches!(
        transport,
        NewConnectionTransport::Ssh
            | NewConnectionTransport::Mosh
            | NewConnectionTransport::StandaloneSftp
    ) && !connection_timeout_drafts_valid(form)
    {
        form.error = Some(i18n.t("ssh.form.connect_timeout_invalid"));
        return None;
    }
    if transport == NewConnectionTransport::Ssh {
        if !crate::form_state::connection_keep_alive_interval_valid(form) {
            form.error = Some(i18n.t("ssh.form.keep_alive_interval_invalid"));
            return None;
        }
        if !crate::form_state::connection_keep_alive_count_max_valid(form) {
            form.error = Some(i18n.t("ssh.form.keep_alive_count_max_invalid"));
            return None;
        }
    }
    match transport {
        NewConnectionTransport::Ftp => return Some(FormSubmission::Ftp),
        NewConnectionTransport::StandaloneSftp if parent.is_none() => {
            return Some(FormSubmission::StandaloneSftp);
        }
        _ => {}
    }
    if parent.is_none() && mode == NewConnectionFormMode::NewConnection {
        let native = match transport {
            NewConnectionTransport::LocalTerminal => Some(FormSubmission::LocalTerminal),
            NewConnectionTransport::Sqlite => Some(FormSubmission::Sqlite),
            NewConnectionTransport::Serial => Some(FormSubmission::Serial),
            NewConnectionTransport::Telnet => Some(FormSubmission::Telnet),
            NewConnectionTransport::Container => Some(FormSubmission::Container),
            NewConnectionTransport::Ble => Some(FormSubmission::Ble),
            NewConnectionTransport::Mosh => Some(FormSubmission::Mosh),
            NewConnectionTransport::Et => Some(FormSubmission::Et),
            NewConnectionTransport::Rdp
            | NewConnectionTransport::Vnc
            | NewConnectionTransport::Spice => Some(FormSubmission::RemoteDesktop),
            NewConnectionTransport::WslGraphics => Some(FormSubmission::WslGraphics),
            _ => None,
        };
        if native.is_some() {
            return native;
        }
    }
    if parent.is_none() {
        match mode {
            NewConnectionFormMode::SavedConnectionPrompt => {
                return Some(FormSubmission::SavedAuthentication);
            }
            NewConnectionFormMode::EditProperties => return Some(FormSubmission::Edit),
            NewConnectionFormMode::DuplicateTemplate => return Some(FormSubmission::Duplicate),
            NewConnectionFormMode::NewConnection => {}
        }
    }
    Some(match action {
        NewConnectionSubmitAction::Connect => {
            if form.transport == NewConnectionTransport::Ssh && form.login_editor.enabled {
                form.error = Some(i18n.t("ssh.login_actions.save_required"));
                return None;
            }
            form.save_connection = false;
            let terminal_options = SshTerminalConnectionOptions::from_form(form);
            FormSubmission::Connect(match parent {
                Some(parent_id) => SshConnectionIntent::DrillDown {
                    parent_id,
                    saved_prefix_count: 0,
                    saved_connection_id: None,
                    terminal_options,
                },
                None => SshConnectionIntent::Connect(terminal_options),
            })
        }
        NewConnectionSubmitAction::Save => FormSubmission::Save {
            parent,
            connect: false,
        },
        NewConnectionSubmitAction::SaveAndConnect => FormSubmission::Save {
            parent,
            connect: true,
        },
    })
}

pub struct PendingBleOpen {
    pub form_id: uuid::Uuid,
    pub adapter_guard: Option<BleAdapterGuard>,
    pub selected_device: Option<oxideterm_ble::BlePeripheralId>,
    pub adapter_mac: Option<String>,
    pub device_mac: Option<String>,
    pub device_name: Option<String>,
    pub platform_identifier: Option<String>,
    pub service_uuid: String,
    pub label: String,
    pub title: String,
    pub terminal_options: ConnectionTerminalOptions,
    pub runtime_options: oxideterm_terminal::SerialRuntimeOptions,
    pub mtu: Option<u16>,
    pub write_without_response: bool,
    pub pre_connect_command: Option<String>,
}

pub fn prepare_serial_form(
    form: &mut NewConnectionForm,
    store: &ConnectionStore,
    i18n: &I18n,
    action: NewConnectionSubmitAction,
) -> Option<(
    SerialSessionConfig,
    String,
    ConnectionTerminalOptions,
    Option<SaveSerialProfileRequest>,
)> {
    let port_path = form.serial_port_path.trim().to_string();
    let baud_rate = form.serial_baud_rate.trim().parse::<u32>().ok();
    if port_path.is_empty() {
        form.error = Some(i18n.t("modals.new_connection.serial_port_required"));
        return None;
    }
    let Some(baud_rate) = baud_rate.filter(|baud| *baud > 0) else {
        form.error = Some(i18n.t("modals.new_connection.serial_invalid_baud_rate"));
        return None;
    };
    let runtime_options = form
        .serial_profile_id
        .as_deref()
        .and_then(|id| {
            store
                .serial_profiles()
                .iter()
                .find(|profile| profile.id == id)
        })
        .map(terminal_serial_runtime_options_from_profile)
        .unwrap_or_default();
    let config = SerialSessionConfig {
        pre_connect_command: (!form.pre_connect_command.trim().is_empty())
            .then(|| form.pre_connect_command.trim().to_string()),
        port_path: port_path.clone(),
        baud_rate,
        data_bits: form.serial_data_bits,
        stop_bits: form.serial_stop_bits,
        parity: form.serial_parity,
        flow_control: form.serial_flow_control,
        runtime_options,
    };
    let editing_profile_id = form.serial_profile_id.clone();
    let existing_connect_on_open = editing_profile_id.as_deref().and_then(|id| {
        store
            .serial_profiles()
            .iter()
            .find(|profile| profile.id == id)
            .map(|profile| profile.connect_on_open)
    });
    // Editing always updates the persisted asset and preserves hidden sync metadata.
    let should_save_profile =
        editing_profile_id.is_some() || action != NewConnectionSubmitAction::Connect;
    let save_request = should_save_profile.then(|| SaveSerialProfileRequest {
        id: editing_profile_id,
        name: serial_profile_name_or_port(&form.serial_profile_name, &port_path),
        group: serial_profile_group_from_form(&form.group, i18n),
        notes: saved_profile_notes(&form.notes),
        icon: asset_icon_from_form(&form.icon),
        color: asset_color_from_form(&form.color),
        icon_background_color: asset_color_from_form(&form.icon_background_color),
        port_path,
        baud_rate: Some(baud_rate),
        data_bits: Some(form.serial_data_bits),
        stop_bits: Some(form.serial_stop_bits),
        parity: Some(serial_profile_parity_from_terminal(form.serial_parity)),
        flow_control: Some(serial_profile_flow_from_terminal(form.serial_flow_control)),
        input_line_ending: None,
        output_line_ending: None,
        terminal: form.terminal.clone(),
        pre_connect_command: (!form.pre_connect_command.trim().is_empty())
            .then(|| form.pre_connect_command.trim().to_string()),
        connect_on_open: existing_connect_on_open,
    });
    form.pending = true;
    form.error = None;
    Some((
        config,
        form.serial_profile_name.clone(),
        form.terminal.clone(),
        save_request,
    ))
}

pub fn prepare_telnet_form(
    form: &mut NewConnectionForm,
    store: &ConnectionStore,
    i18n: &I18n,
    action: NewConnectionSubmitAction,
) -> Option<(
    TelnetSessionConfig,
    SavedUpstreamProxyPolicy,
    ConnectionTerminalOptions,
    Option<SaveTelnetProfileRequest>,
)> {
    let host = form.host.trim().to_string();
    let port = form.port.trim().parse::<u16>().ok();
    if host.is_empty() {
        form.error = Some(i18n.t("modals.new_connection.telnet_host_required"));
        return None;
    }
    let Some(port) = port else {
        form.error = Some(i18n.t("modals.new_connection.telnet_invalid_port"));
        return None;
    };
    let editing_profile_id = form.telnet_profile_id.clone();
    let mut upstream_proxy = match saved_upstream_proxy_policy_from_form(form) {
        Ok(policy) => policy,
        Err(error) => {
            form.error = Some(error.to_string());
            return None;
        }
    };
    if let SavedUpstreamProxyPolicy::Custom { proxy } = &mut upstream_proxy
        && let SavedUpstreamProxyAuth::Password {
            keychain_id,
            plaintext_password,
            ..
        } = &mut proxy.auth
        && plaintext_password.is_some()
    {
        // An explicitly edited password overrides the old protected-store reference.
        *keychain_id = None;
    }
    let existing_connect_on_open = editing_profile_id.as_deref().and_then(|id| {
        store
            .telnet_profiles()
            .iter()
            .find(|profile| profile.id == id)
            .map(|profile| profile.connect_on_open)
    });
    // Editing always updates the persisted asset and preserves hidden sync metadata.
    let should_save_profile =
        editing_profile_id.is_some() || action != NewConnectionSubmitAction::Connect;
    let save_request = should_save_profile.then(|| SaveTelnetProfileRequest {
        input_line_ending: Some(form.telnet_input_line_ending),
        output_line_ending: Some(form.telnet_output_line_ending),
        upstream_proxy: Some(upstream_proxy.clone()),
        id: editing_profile_id,
        name: telnet_profile_name_or_endpoint(&form.telnet_profile_name, &host, port),
        group: serial_profile_group_from_form(&form.group, i18n),
        notes: saved_profile_notes(&form.notes),
        icon: asset_icon_from_form(&form.icon),
        color: asset_color_from_form(&form.color),
        icon_background_color: asset_color_from_form(&form.icon_background_color),
        host: host.clone(),
        port,
        terminal: form.terminal.clone(),
        pre_connect_command: (!form.pre_connect_command.trim().is_empty())
            .then(|| form.pre_connect_command.trim().to_string()),
        connect_on_open: existing_connect_on_open,
    });
    let config = TelnetSessionConfig {
        pre_connect_command: (!form.pre_connect_command.trim().is_empty())
            .then(|| form.pre_connect_command.trim().to_string()),
        host,
        port,
        line_endings: oxideterm_terminal::TelnetLineEndings {
            input: terminal_serial_line_ending_from_profile(form.telnet_input_line_ending),
            output: terminal_serial_line_ending_from_profile(form.telnet_output_line_ending),
        },
        term_type: form.terminal.term_type.clone(),
    };
    let terminal_options = form.terminal.clone();
    form.pending = true;
    form.error = None;
    Some((config, upstream_proxy, terminal_options, save_request))
}

fn prepare_saved_bootstrap_proxy_chain(
    form: &mut NewConnectionForm,
    store: &ConnectionStore,
    i18n: &I18n,
    persisted_proxy_chain: &[SavedProxyHop],
) -> anyhow::Result<Vec<SavedProxyHop>> {
    let missing_credentials_message = i18n.t("sessions.saved_next_hop.missing_credentials");
    let saved_auth_copies =
        saved_proxy_hop_auth_copies(store, &form.proxy_hops, &missing_credentials_message)?;
    let edit_sources = form
        .proxy_hops
        .iter()
        .map(|hop| EditedProxyHopSource {
            persisted_proxy_hop_index: hop.persisted_proxy_hop_index,
            has_explicit_secret_draft: hop.has_explicit_secret_draft(),
        })
        .collect();
    let mut proxy_chain = form
        .proxy_hops
        .iter_mut()
        .map(saved_standalone_sftp_proxy_hop_from_form)
        .collect::<anyhow::Result<Vec<_>>>()?;
    preserve_edited_proxy_hop_auth(
        &mut proxy_chain,
        persisted_proxy_chain,
        edit_sources,
        saved_auth_copies,
        &missing_credentials_message,
    )?;
    Ok(proxy_chain)
}

pub fn prepare_mosh_form(
    form: &mut NewConnectionForm,
    store: &ConnectionStore,
    i18n: &I18n,
    action: NewConnectionSubmitAction,
) -> Option<(
    Option<PreparedMoshConnect>,
    Option<SaveMoshProfileRequest>,
    Option<AuthMethod>,
)> {
    let host = form.host.trim().to_string();
    let username = form.username.trim().to_string();
    let ssh_port = form
        .port
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0);
    if host.is_empty() || username.is_empty() || ssh_port.is_none() {
        form.error = Some(i18n.t("ssh.form.validation_required"));
        return None;
    }
    match form.auth_tab {
        _ if form.shared_credential_id.is_some() => {}
        SshAuthTab::SshKey if form.key_path.trim().is_empty() => {
            form.error = Some(i18n.t("ssh.form.key_path_required"));
            return None;
        }
        SshAuthTab::ManagedKey if form.managed_key_id.trim().is_empty() => {
            form.error = Some(i18n.t("ssh.form.managed_key_required"));
            return None;
        }
        SshAuthTab::Certificate
            if form.key_path.trim().is_empty() || form.cert_path.trim().is_empty() =>
        {
            form.error = Some(i18n.t("ssh.form.certificate_paths_required"));
            return None;
        }
        _ => {}
    }
    if let Err(error) = validate_proxy_chain_form(form) {
        form.error = Some(error);
        return None;
    }
    let udp_port = match parse_mosh_udp_port(&form.mosh_udp_port) {
        Ok(udp_port) => udp_port,
        Err(_) => {
            form.error = Some(i18n.t("mosh.form.invalid_udp_port"));
            return None;
        }
    };
    let server_executable = form.mosh_server_executable.trim().to_string();
    if server_executable.is_empty() {
        form.error = Some(i18n.t("mosh.form.server_executable_required"));
        return None;
    }
    let title = if form.name.trim().is_empty() {
        format!("{username}@{host}")
    } else {
        form.name.trim().to_string()
    };
    let options = MoshConnectionOptions {
        origin: form.terminal_origin,
        saved_profile_id: form
            .standalone_connection_id
            .as_ref()
            .and(form.mosh_profile_id.clone()),
        server_executable: server_executable.clone(),
        default_project_directory: form.normalized_project_directory(),
        udp_host_override: (!form.mosh_udp_host.trim().is_empty())
            .then(|| form.mosh_udp_host.trim().to_string()),
        udp_port,
        ip_family: form.mosh_ip_family,
        prediction: form.mosh_prediction,
        locale: (!form.mosh_locale.trim().is_empty()).then(|| form.mosh_locale.trim().to_string()),
        terminal: form.terminal.clone(),
        public_mcp_open_token: None,
        runtime_connection_attempt_id: None,
    };
    let ssh_port = ssh_port.expect("validated Mosh SSH port must exist");

    if action == NewConnectionSubmitAction::Connect {
        let saved_proxy_hop_auth = match saved_proxy_hop_auth_from_store(
            store,
            form,
            &i18n.t("sessions.saved_next_hop.missing_credentials"),
        ) {
            Ok(auth) => auth,
            Err(error) => {
                form.error = Some(error);
                return None;
            }
        };
        let proxy_chain = proxy_chain_from_form(
            store,
            form,
            RuntimeSecretHandoff::Move,
            saved_proxy_hop_auth,
        );
        let Some(auth) = runtime_mosh_auth_from_form(form, store) else {
            form.error = Some(i18n.t("settings_view.ssh_login.unavailable"));
            return None;
        };
        let config = SshConfig {
            host,
            port: ssh_port,
            username,
            auth,
            proxy_chain,
            identity_agent: identity_agent_from_form(&form.identity_agent),
            legacy_ssh_compatibility: form.legacy_ssh_compatibility,
            ssh_algorithms: form.ssh_algorithms.clone(),
            strict_host_key_checking: true,
            pre_connect_command: (!form.pre_connect_command.trim().is_empty())
                .then(|| form.pre_connect_command.trim().to_string()),
            ..SshConfig::default()
        };
        let config = if let Some(profile_id) = &options.saved_profile_id {
            let Some(profile) = store.get_mosh_profile(profile_id) else {
                form.error = Some(i18n.t("settings_view.ssh_login.unavailable"));
                return None;
            };
            if config.uses_shared_login_credential()
                && form.saved_identity
                    != oxideterm_connections::SavedSshIdentity::mosh_route(profile)
            {
                form.error = Some(i18n.t("modals.new_connection.saved_identity_changed"));
                return None;
            }
            config.bind_mosh_login_route(profile)
        } else {
            config
        };
        form.confirm_login_credential_endpoints();
        form.pending = true;
        form.error = Some(i18n.t("ssh.form.checking_host_key"));
        return Some((
            Some(PreparedMoshConnect {
                config,
                title,
                options,
            }),
            None,
            None,
        ));
    }

    let existing_profile = form
        .mosh_profile_id
        .as_deref()
        .and_then(|id| store.get_mosh_profile(id))
        .cloned();
    let proxy_chain = match prepare_saved_bootstrap_proxy_chain(
        form,
        store,
        i18n,
        existing_profile
            .as_ref()
            .map_or(&[], |profile| profile.proxy_chain.as_slice()),
    ) {
        Ok(proxy_chain) => proxy_chain,
        Err(error) => {
            form.error = Some(error.to_string());
            return None;
        }
    };
    let auth_override = (action == NewConnectionSubmitAction::SaveAndConnect
        && form.shared_credential_id.is_none()
        && form.auth_tab == SshAuthTab::Password
        && !mosh_password_draft_is_persistent(form))
    .then(|| runtime_mosh_auth_from_form(form, store))
    .flatten();
    let auth = saved_mosh_auth_from_form(form);
    let request = SaveMoshProfileRequest {
        id: form.mosh_profile_id.clone(),
        name: title,
        group: serial_profile_group_from_form(&form.group, i18n),
        notes: saved_profile_notes(&form.notes),
        icon: asset_icon_from_form(&form.icon),
        color: asset_color_from_form(&form.color),
        icon_background_color: asset_color_from_form(&form.icon_background_color),
        host,
        ssh_port,
        username,
        auth,
        proxy_chain,
        server_executable,
        default_project_directory: options.default_project_directory,
        udp_host_override: options.udp_host_override,
        udp_port,
        ip_family: options.ip_family,
        prediction: options.prediction,
        locale: options.locale,
        identity_agent: identity_agent_from_form(&form.identity_agent),
        legacy_ssh_compatibility: form.legacy_ssh_compatibility,
        ssh_algorithms: form.ssh_algorithms.clone(),
        terminal: form.terminal.clone(),
        pre_connect_command: (!form.pre_connect_command.trim().is_empty())
            .then(|| form.pre_connect_command.trim().to_string()),
    };
    form.confirm_login_credential_endpoints();
    form.pending = true;
    form.error = None;
    Some((None, Some(request), auth_override))
}

pub fn prepare_standalone_sftp_form(
    form: &mut NewConnectionForm,
    store: &ConnectionStore,
    i18n: &I18n,
    action: NewConnectionSubmitAction,
) -> Option<(
    SaveStandaloneSftpProfileRequest,
    Option<AuthMethod>,
    Option<AuthMethod>,
)> {
    if form.name.trim().is_empty()
        && !form.host.trim().is_empty()
        && !form.username.trim().is_empty()
    {
        form.name = format!("{}@{}", form.username.trim(), form.host.trim());
    }
    let existing_profile = form
        .standalone_sftp_profile_id
        .as_deref()
        .and_then(|id| store.get_standalone_sftp_profile(id))
        .cloned();
    let existing_auth = existing_profile
        .as_ref()
        .map(|profile| profile.auth.clone());
    let base_request = if existing_auth.is_some() {
        save_request_from_form_with_existing_auth(
            form,
            form.standalone_sftp_profile_id.clone(),
            existing_auth.as_ref(),
        )
    } else {
        save_request_from_form_with_proxy_hop_prefix(
            form,
            &mut [],
            form.standalone_sftp_profile_id.clone(),
        )
    };
    let base_request = match base_request {
        Ok(request) => request,
        Err(error) => {
            form.error = Some(error.to_string());
            return None;
        }
    };
    let auth_override = (action == NewConnectionSubmitAction::SaveAndConnect
        && form.shared_credential_id.is_none()
        && form.auth_tab == SshAuthTab::Password
        && !form.save_password)
        .then(|| {
            if form.empty_password {
                form.password.zeroize();
                AuthMethod::password("")
            } else if form.password.is_empty() {
                AuthMethod::password_prompt()
            } else {
                AuthMethod::password_secret(take_zeroizing_secret(&mut form.password))
            }
        });
    let secondary_endpoint =
        if form.standalone_sftp_transfer_mode == StandaloneSftpTransferMode::RemoteRemote {
            match saved_standalone_sftp_secondary_endpoint_from_form(
                store,
                &mut form.standalone_sftp_secondary,
                existing_profile
                    .as_ref()
                    .and_then(|profile| profile.secondary_endpoint.as_ref()),
                &i18n.t("sessions.saved_next_hop.missing_credentials"),
            ) {
                Ok(endpoint) => Some(endpoint),
                Err(error) => {
                    form.error = Some(error.to_string());
                    return None;
                }
            }
        } else {
            None
        };
    let secondary_auth_override = (action == NewConnectionSubmitAction::SaveAndConnect
        && form.standalone_sftp_transfer_mode == StandaloneSftpTransferMode::RemoteRemote
        && form
            .standalone_sftp_secondary
            .shared_credential_id
            .is_none()
        && form.standalone_sftp_secondary.auth_tab == SshAuthTab::Password
        && !form.standalone_sftp_secondary.save_password)
        .then(|| {
            let endpoint = &mut form.standalone_sftp_secondary;
            if endpoint.empty_password {
                endpoint.password.zeroize();
                AuthMethod::password("")
            } else if endpoint.password.is_empty() {
                AuthMethod::password_prompt()
            } else {
                AuthMethod::password_secret(take_zeroizing_secret(&mut endpoint.password))
            }
        });
    let request = SaveStandaloneSftpProfileRequest {
        id: base_request.id,
        name: base_request.name,
        group: base_request.group,
        notes: base_request.notes,
        icon: base_request.icon,
        color: base_request.color,
        icon_background_color: base_request.icon_background_color,
        host: base_request.host,
        port: base_request.port,
        username: base_request.username,
        auth: base_request.auth,
        connect_timeout_seconds: base_request.connect_timeout_seconds,
        proxy_chain: base_request.proxy_chain,
        upstream_proxy: base_request.upstream_proxy,
        proxy_command: base_request.proxy_command,
        identity_agent: base_request.identity_agent,
        legacy_ssh_compatibility: base_request.legacy_ssh_compatibility,
        ssh_algorithms: base_request.ssh_algorithms,
        initial_remote_path: (!form.sftp_initial_remote_path.trim().is_empty())
            .then(|| form.sftp_initial_remote_path.trim().to_string()),
        transfer_mode: form.standalone_sftp_transfer_mode,
        secondary_endpoint,
        pre_connect_command: (!form.pre_connect_command.trim().is_empty())
            .then(|| form.pre_connect_command.trim().to_string()),
    };
    form.confirm_login_credential_endpoints();
    if request.secondary_endpoint.is_some() {
        form.standalone_sftp_secondary
            .login_credential_awaits_endpoint = false;
        for hop in &mut form.standalone_sftp_secondary.proxy_hops {
            hop.login_credential_awaits_endpoint = false;
        }
    }
    form.pending = true;
    form.error = None;
    Some((request, auth_override, secondary_auth_override))
}

pub fn prepare_remote_desktop_form(
    form: &mut NewConnectionForm,
    store: &ConnectionStore,
    i18n: &I18n,
    action: NewConnectionSubmitAction,
    settings: &PersistedSettings,
    reconnect_profile: Option<&RemoteDesktopProfile>,
) -> Option<(
    RemoteDesktopConnectionProfile,
    Option<SaveRemoteDesktopProfileRequest>,
    Option<SecretString>,
    Option<String>,
)> {
    let Some(protocol) = remote_desktop_protocol_for_transport(form.transport) else {
        return None;
    };
    let host = form.host.trim().to_string();
    let port = form
        .port
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0);
    if host.is_empty() {
        form.error = Some(i18n.t("modals.new_connection.remote_desktop_host_required"));
        return None;
    }
    let Some(port) = port else {
        form.error = Some(i18n.t("modals.new_connection.remote_desktop_invalid_port"));
        return None;
    };
    if protocol == RemoteDesktopProtocol::Rdp && form.username.trim().is_empty() {
        form.error = Some(i18n.t("modals.new_connection.remote_desktop_username_required"));
        return None;
    }
    if form
        .remote_desktop_ssh_gateway_connection_id
        .as_deref()
        .is_some_and(|connection_id| store.get(connection_id).is_none())
    {
        form.error = Some(i18n.t("modals.new_connection.remote_desktop_ssh_gateway_missing"));
        return None;
    }
    let editing_profile_id = form.remote_desktop_profile_id.clone();
    let existing_profile = editing_profile_id
        .as_deref()
        .and_then(|id| store.get_remote_desktop_profile(id))
        .cloned();
    let has_saved_credential = form.saved_password_keychain_id.is_some();
    if protocol == RemoteDesktopProtocol::Rdp
        && action != NewConnectionSubmitAction::Save
        && form.password.is_empty()
        && !form.empty_password
        && !has_saved_credential
    {
        form.error = Some(i18n.t("modals.new_connection.remote_desktop_password_required"));
        return None;
    }
    let supports_proxy = matches!(
        protocol,
        RemoteDesktopProtocol::Rdp | RemoteDesktopProtocol::Vnc
    );
    let proxy_policy = if supports_proxy {
        match rdp_proxy_policy_from_form(form) {
            Ok(policy) => policy,
            Err(key) => {
                form.error = Some(i18n.t(key));
                return None;
            }
        }
    } else {
        SavedUpstreamProxyPolicy::Direct
    };
    let socks_proxy = if supports_proxy && action != NewConnectionSubmitAction::Save {
        match oxideterm_session_adapter::rdp_socks_proxy_from_saved_policy(
            store,
            settings,
            &proxy_policy,
            form.remote_desktop_ssh_gateway_connection_id.is_some(),
        ) {
            Ok(proxy) => proxy,
            Err(error) => {
                form.error = Some(format!(
                    "{}: {error}",
                    i18n.t("modals.new_connection.remote_desktop_proxy_failed")
                ));
                return None;
            }
        }
    } else {
        None
    };
    let label = remote_desktop_profile_label(&form.name, protocol, &host, port);
    let username = Some(form.username.trim().to_string()).filter(|username| !username.is_empty());
    let password = if form.empty_password {
        Some(SecretString::default())
    } else if !form.password.is_empty() {
        // Move the UI draft into a zeroizing type before saving or starting a worker.
        Some(SecretString::from(std::mem::take(&mut form.password)))
    } else {
        None
    };
    let save_credential = form.save_password || form.empty_password;
    let ssh_gateway_connection_id = form.remote_desktop_ssh_gateway_connection_id.clone();
    let should_save = editing_profile_id.is_some() || action != NewConnectionSubmitAction::Connect;
    let (credential_to_save, runtime_password) = if should_save && save_credential {
        // Saving and connecting reloads the protected value below instead of cloning it.
        (password, None)
    } else {
        (None, password)
    };
    let clear_credential = credential_to_save.is_none()
        && ((has_saved_credential && !save_credential)
            || existing_profile.as_ref().is_some_and(|p| p.empty_password));

    let source_profile = existing_profile.as_ref().or(reconnect_profile);
    let domain = if protocol == RemoteDesktopProtocol::Rdp {
        Some(form.rdp_domain.trim())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    } else {
        source_profile.and_then(|profile| profile.domain.clone())
    };
    let read_only = if protocol == RemoteDesktopProtocol::Spice {
        form.remote_desktop_read_only
    } else {
        source_profile.is_some_and(|profile| profile.read_only)
    };
    let mut session_options = form.remote_desktop_session_options.clone();
    if protocol == RemoteDesktopProtocol::Spice {
        let tls_text = form.spice_tls_port_text.trim();
        session_options.spice.tls_port = if tls_text.is_empty() {
            None
        } else {
            match tls_text.parse::<u16>().ok().filter(|port| *port > 0) {
                Some(port) => Some(port),
                None => {
                    form.error = Some(i18n.t("modals.new_connection.remote_desktop_invalid_port"));
                    form.focused_field = crate::NewConnectionField::SpiceTlsPort;
                    return None;
                }
            }
        };
    }
    let save_request = should_save.then(|| SaveRemoteDesktopProfileRequest {
        id: editing_profile_id,
        name: label.clone(),
        group: serial_profile_group_from_form(&form.group, i18n),
        notes: saved_profile_notes(&form.notes),
        icon: asset_icon_from_form(&form.icon),
        color: asset_color_from_form(&form.color),
        icon_background_color: asset_color_from_form(&form.icon_background_color),
        protocol,
        host: host.clone(),
        port,
        username: username.clone(),
        domain: domain.clone(),
        ssh_gateway_connection_id: form.remote_desktop_ssh_gateway_connection_id.clone(),
        upstream_proxy: Some(proxy_policy),
        credential_ref: None,
        credential: credential_to_save,
        clear_credential,
        read_only,
        session_options: session_options.clone(),
        pre_connect_command: (!form.pre_connect_command.trim().is_empty())
            .then(|| form.pre_connect_command.trim().to_string()),
    });
    let profile = RemoteDesktopConnectionProfile {
        pre_connect_command: (!form.pre_connect_command.trim().is_empty())
            .then(|| form.pre_connect_command.trim().to_string()),
        id: format!("new-remote-desktop-{}", uuid::Uuid::new_v4()),
        label,
        protocol,
        endpoint: RemoteDesktopEndpoint::new(host, port),
        transport_endpoint: None,
        shared_folder: if matches!(
            protocol,
            RemoteDesktopProtocol::Rdp | RemoteDesktopProtocol::Spice
        ) {
            form.rdp_shared_folder.clone()
        } else {
            None
        },
        shared_folder_writable: matches!(
            protocol,
            RemoteDesktopProtocol::Rdp | RemoteDesktopProtocol::Spice
        ) && form.rdp_shared_folder.is_some()
            && form.rdp_shared_folder_writable,
        socks_proxy,
        username,
        domain,
        credential_ref: None,
        read_only,
        // A reconnect reuses the profile, so keep the user's per-session
        // redirection choices on the profile instead of rebuilding defaults.
        session_options,
    };
    form.pending = true;
    form.error = None;
    Some((
        profile,
        save_request,
        runtime_password,
        ssh_gateway_connection_id,
    ))
}

pub fn prepare_ble_form(
    form: &mut NewConnectionForm,
    store: &ConnectionStore,
    i18n: &I18n,
    action: NewConnectionSubmitAction,
) -> Option<(PendingBleOpen, Option<SaveBleProfileRequest>)> {
    let editing_id = form.ble.profile_id.clone();
    let existing = editing_id.as_deref().and_then(|id| {
        store
            .ble_profiles()
            .iter()
            .find(|profile| profile.id == id)
            .cloned()
    });
    // The open button is gated on a selected service that carries
    // both notify and write characteristics; re-check the selection
    // here because stale scan state can outlive the gating pass.
    // Saving an existing profile keeps working without a live scan.
    let selection = form
        .ble
        .selected_device_id
        .clone()
        .zip(form.ble.selected_service_uuid);
    if selection.is_none() && (action != NewConnectionSubmitAction::Save || existing.is_none()) {
        form.error = Some(i18n.t("modals.new_connection.ble_open_failed"));
        return None;
    }
    let (device_id, service_uuid) = selection.unzip();
    let device = device_id.as_ref().and_then(|device_id| {
        form.ble
            .devices
            .iter()
            .find(|device| &device.id == device_id)
            .cloned()
    });
    let device_label = device
        .as_ref()
        .map(|device| {
            device
                .name
                .clone()
                .unwrap_or_else(|| device.address.clone())
        })
        .unwrap_or_default();
    // A live selection is the authority; otherwise the stored identity
    // keeps an edit saveable while the device is out of scan range.
    let (adapter_mac, device_mac, device_name, service_uuid_text) = if let Some(device) = &device {
        (
            form.ble
                .adapters
                .get(form.ble.selected_adapter_index)
                .and_then(|adapter| adapter.adapter_mac.clone()),
            device.persistent_address().map(ToOwned::to_owned),
            device.name.clone(),
            service_uuid
                .expect("selection paired a service")
                .to_string(),
        )
    } else {
        match &existing {
            Some(profile) => (
                profile.adapter_mac.clone(),
                profile.device_mac.clone(),
                profile.device_name.clone(),
                profile.service_uuid.clone(),
            ),
            None => (None, None, None, String::new()),
        }
    };
    let profile_name = {
        let name = form.ble.profile_name.trim();
        if name.is_empty() {
            device_label
        } else {
            name.to_string()
        }
    };
    // The macOS CoreBluetooth identifier is the only platform-local
    // identity worth persisting: a live selection refreshes it, an
    // edit without re-selection keeps the stored value.
    let platform_identifier = if let Some(device_id) = &device_id {
        cfg!(target_vendor = "apple").then(|| device_id.to_string())
    } else {
        existing
            .as_ref()
            .and_then(|profile| profile.platform_identifier.clone())
    };
    // MTU is a text input in the form; an empty draft means "platform
    // default" and anything else must parse inside the BLE spec range.
    let mtu_text = form.ble.mtu.trim();
    let mtu = if mtu_text.is_empty() {
        None
    } else {
        match mtu_text.parse::<u16>() {
            Ok(value)
                if (oxideterm_connections::BLE_ATT_MTU_MIN
                    ..=oxideterm_connections::BLE_ATT_MTU_MAX)
                    .contains(&value) =>
            {
                Some(value)
            }
            _ => {
                form.error = Some(i18n.t("modals.new_connection.ble_mtu_invalid"));
                return None;
            }
        }
    };
    let should_save = editing_id.is_some() || action != NewConnectionSubmitAction::Connect;
    let save_request = should_save.then(|| SaveBleProfileRequest {
        id: editing_id.clone(),
        name: profile_name.clone(),
        group: serial_profile_group_from_form(&form.group, i18n),
        notes: saved_profile_notes(&form.notes),
        icon: asset_icon_from_form(&form.icon),
        color: asset_color_from_form(&form.color),
        icon_background_color: asset_color_from_form(&form.icon_background_color),
        adapter_mac: adapter_mac.clone(),
        device_mac: device_mac.clone(),
        device_name: device_name.clone(),
        platform_identifier: platform_identifier.clone(),
        service_uuid: service_uuid_text.clone(),
        terminal: form.terminal.clone(),
        input_line_ending: Some(form.ble.input_line_ending),
        output_line_ending: Some(form.ble.output_line_ending),
        send_mode: Some(form.ble.send_mode),
        display_mode: Some(form.ble.display_mode),
        local_echo: Some(form.ble.local_echo),
        mtu: Some(mtu),
        write_without_response: Some(form.ble.write_without_response),
        pre_connect_command: (!form.pre_connect_command.trim().is_empty())
            .then(|| form.pre_connect_command.trim().to_string()),
        connect_on_open: existing.as_ref().map(|profile| profile.connect_on_open),
    });
    let open = PendingBleOpen {
        form_id: form.ble.instance_id,
        // The adapter that produced the user's selection is handed
        // to the resolver so the discovered peripheral stays
        // addressable while the card reports the short re-check.
        adapter_guard: form.ble.adapter_guard.take(),
        selected_device: device_id,
        adapter_mac,
        device_mac,
        device_name,
        platform_identifier,
        service_uuid: service_uuid_text,
        title: format!("BLE {}", profile_name),
        label: profile_name,
        terminal_options: form.terminal.clone(),
        runtime_options: terminal_serial_runtime_options_from_ble_form(&form),
        mtu,
        write_without_response: form.ble.write_without_response,
        pre_connect_command: (!form.pre_connect_command.trim().is_empty())
            .then(|| form.pre_connect_command.trim().to_string()),
    };
    form.pending = true;
    form.error = None;
    Some((open, save_request))
}

pub fn prepare_ftp_form(
    form: &mut NewConnectionForm,
    store: &mut ConnectionStore,
    i18n: &I18n,
    action: NewConnectionSubmitAction,
    settings: &PersistedSettings,
) -> Option<(FtpProfile, oxideterm_ftp::ConnectOptions, bool)> {
    if form.pending {
        return None;
    }
    let existing = form
        .ftp_profile_id
        .as_deref()
        .and_then(|id| store.get_ftp_profile(id))
        .cloned();
    // Opening a saved profile is not consent to try the account with an empty
    // password. Leave explicit empty logins from the connection editor intact.
    if action == NewConnectionSubmitAction::Connect
        && !form.ftp_login_prompt
        && form.password.is_empty()
        && form.saved_password_keychain_id.is_none()
        && existing
            .as_ref()
            .is_some_and(|profile| profile.password_keychain_id.is_none())
    {
        form.ftp_login_prompt = true;
        form.focused_field = crate::NewConnectionField::Password;
        form.field_focused = true;
        form.empty_password = false;
        form.save_password = false;
        form.error = None;
        crate::form_state::clear_connection_selection(form);
        return None;
    }
    let prepare = || -> Result<_, String> {
        let security = if form.ftp_tls {
            FtpSecurity::ExplicitTls
        } else {
            FtpSecurity::Plain
        };
        let mut profile = match form.ftp_profile_id.as_deref() {
            Some(_) => {
                existing.ok_or_else(|| i18n.t("modals.new_connection.ftp_profile_missing"))?
            }
            None => FtpProfile::new(
                form.name.clone(),
                form.host.clone(),
                form.username.clone(),
                security,
            ),
        };
        let port = form
            .port
            .trim()
            .parse::<u16>()
            .map_err(|_| i18n.t("modals.new_connection.ftp_invalid"))?;
        if form.ftp_login_prompt {
            // A password-only prompt cannot edit a profile or follow a changed target.
            if profile.host != form.host
                || profile.port != port
                || profile.username != form.username
                || profile.security != security
                || profile.password_keychain_id != form.saved_password_keychain_id
            {
                return Err(i18n.t("modals.new_connection.ftp_profile_changed"));
            }
            if form.empty_password {
                form.password.zeroize();
            } else if form.password.is_empty() {
                return Err(i18n.t("sessionManager.edit_properties.password_required"));
            }
        } else {
            profile.name = form.name.clone();
            profile.host = form.host.trim().into();
            profile.username = form.username.trim().into();
            profile.security = security;
            profile.passive_mode = form.ftp_passive_mode;
            profile.port = port;
            profile.connect_timeout_seconds = form
                .connect_timeout_seconds_text
                .trim()
                .parse::<u64>()
                .map_err(|_| i18n.t("ssh.form.connect_timeout_invalid"))?;
            profile.group =
                if form.group.trim().is_empty() || form.group == i18n.t("ssh.form.ungrouped") {
                    None
                } else {
                    Some(form.group.clone())
                };
            profile.notes = Some(form.notes.clone());
            profile.initial_path = form.sftp_initial_remote_path.clone();
            profile.icon = Some(form.icon.clone());
            profile.color = Some(form.color.clone());
            profile.icon_background_color = Some(form.icon_background_color.clone());
        }
        profile
            .validate()
            .map_err(|_| i18n.t("modals.new_connection.ftp_invalid"))?;
        if form.password.contains(['\r', '\n', '\0']) {
            return Err(i18n.t("modals.new_connection.ftp_invalid"));
        }
        let connecting = action != NewConnectionSubmitAction::Save;
        let should_save =
            action != NewConnectionSubmitAction::Connect || form.ftp_profile_id.is_some();
        let unavailable = || i18n.t("modals.new_connection.ftp_password_unavailable");
        let read_password = |store: &ConnectionStore, profile: &FtpProfile| {
            store
                .get_ftp_password(&profile.id)
                .map_err(|_| unavailable())?
                .ok_or_else(unavailable)
        };
        // An intentionally empty password is valid. A missing or replaced reference
        // from an open editor must not turn into either an empty login or a new secret.
        if form.password.is_empty()
            && form.saved_password_keychain_id != profile.password_keychain_id
            && (connecting || form.save_password)
        {
            return Err(unavailable());
        }
        let reuse = !form.ftp_login_prompt
            && form.password.is_empty()
            && profile.password_keychain_id.is_some();
        let saved = (reuse && connecting)
            .then(|| read_password(store, &profile))
            .transpose()?;
        // Do not consume a typed proxy password until the saved FTP secret is available.
        if !form.ftp_login_prompt {
            profile.upstream_proxy = saved_upstream_proxy_policy_from_form(form)
                .map_err(|_| i18n.t("modals.new_connection.ftp_proxy_failed"))?;
        }
        let mut password =
            saved.unwrap_or_else(|| SecretString::from(std::mem::take(&mut form.password)));
        if should_save && (!form.ftp_login_prompt || form.save_password) {
            let replace = form.save_password && !reuse;
            profile = store
                .upsert_ftp_profile(SaveFtpProfileRequest {
                    profile,
                    password: replace.then(|| std::mem::take(&mut password)),
                    clear_password: !form.save_password,
                })
                .map_err(|_| i18n.t("modals.new_connection.ftp_save_failed"))?;
            form.ftp_profile_id = Some(profile.id.clone());
            form.saved_password_keychain_id = profile.password_keychain_id.clone();
            if replace && connecting {
                password = read_password(store, &profile)?;
            }
        }
        let proxy = if connecting {
            oxideterm_session_adapter::upstream_proxy_config_from_saved_policy(
                store,
                settings,
                &profile.upstream_proxy,
            )
            .map_err(|_| i18n.t("modals.new_connection.ftp_proxy_failed"))?
        } else {
            Default::default()
        };
        let options = oxideterm_ftp::ConnectOptions {
            host: profile.host.clone(),
            port: profile.port,
            username: profile.username.clone(),
            password: password.into_zeroizing(),
            passive_mode: match profile.passive_mode {
                FtpPassiveMode::Auto => oxideterm_ftp::PassiveMode::Auto,
                FtpPassiveMode::Epsv => oxideterm_ftp::PassiveMode::Epsv,
                FtpPassiveMode::Pasv => oxideterm_ftp::PassiveMode::Pasv,
            },
            security: if security == FtpSecurity::ExplicitTls {
                oxideterm_ftp::Security::ExplicitTls
            } else {
                oxideterm_ftp::Security::Plain
            },
            timeout: Duration::from_secs(profile.connect_timeout_seconds),
            proxy,
        };
        Ok((profile, options, should_save))
    };
    match prepare() {
        Ok(result) => {
            form.pending = action != NewConnectionSubmitAction::Save;
            form.error = None;
            Some(result)
        }
        Err(error) => {
            form.error = Some(error);
            None
        }
    }
}

impl crate::entity::ConnectionFlowEntity {
    pub fn prepare_standalone_sftp_launch(
        &mut self,
        store: &ConnectionStore,
        settings: &PersistedSettings,
        profile: &oxideterm_connections::StandaloneSftpProfile,
        mut secrets: oxideterm_connections::SavedStandaloneSftpProfileRuntimeSecrets,
        auth_override: Option<AuthMethod>,
        secondary_auth_override: Option<AuthMethod>,
    ) -> Option<(SshConfig, crate::launch::SshConnectionIntent)> {
        let secondary_secrets = secrets.secondary_endpoint.take();
        let primary = oxideterm_session_adapter::ssh_config_from_standalone_sftp_profile_with_runtime_secrets(
            store, settings, profile, secrets, auth_override,
        )?;
        let secondary = profile.secondary_endpoint.as_ref().zip(secondary_secrets).and_then(|(endpoint, secrets)| {
            oxideterm_session_adapter::ssh_config_from_standalone_sftp_endpoint_with_runtime_secrets(
                store, settings, &profile.name, endpoint, secrets, secondary_auth_override,
            ).map(|config| config.bind_standalone_sftp_login_route(profile, true))
        });
        if profile.transfer_mode == StandaloneSftpTransferMode::RemoteRemote && secondary.is_none()
        {
            return None;
        }
        let pair_launch_token = secondary.map(|secondary| {
            self.stage_sftp_pair_launch(crate::launch::PendingStandaloneSftpPairLaunch {
                saved_profile_id: profile.id.clone(),
                title: profile.name.clone(),
                primary_initial_remote_path: profile.initial_remote_path.clone(),
                secondary_initial_remote_path: profile
                    .secondary_endpoint
                    .as_ref()
                    .and_then(|endpoint| endpoint.initial_remote_path.clone()),
                primary_config: None,
                secondary_config: Some(secondary),
            })
        });
        Some((
            primary,
            crate::launch::SshConnectionIntent::StandaloneSftp {
                owner: std::sync::Arc::new(
                    self.form.form.as_ref().map(|_| self.form.draft_generation),
                ),
                saved_profile_id: Some(profile.id.clone()),
                initial_remote_path: profile.initial_remote_path.clone(),
                pair_launch_token,
            },
        ))
    }
}

pub enum SavedDesktopOpen {
    Prompt(Box<RemoteDesktopProfile>),
    Launch {
        profile: RemoteDesktopConnectionProfile,
        password: Option<SecretString>,
        gateway: Option<String>,
    },
}

pub fn prepare_saved_desktop_open(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    id: &str,
    i18n: &I18n,
) -> Result<Option<SavedDesktopOpen>, String> {
    let Some(saved) = store.get_remote_desktop_profile(id).cloned() else {
        return Ok(None);
    };
    let password = store.get_remote_desktop_credential(id).map_err(|error| {
        format!(
            "{}: {error}",
            i18n.t("sessionManager.remote_desktop_profiles.open_failed")
        )
    })?;
    let socks_proxy = if matches!(
        saved.protocol,
        RemoteDesktopProtocol::Rdp | RemoteDesktopProtocol::Vnc
    ) {
        if saved.protocol == RemoteDesktopProtocol::Rdp && password.is_none() {
            // Imported and synced profiles may lack device-local credentials.
            return Ok(Some(SavedDesktopOpen::Prompt(Box::new(saved))));
        }
        oxideterm_session_adapter::rdp_socks_proxy_from_saved_policy(
            store,
            settings,
            &saved.upstream_proxy,
            saved.ssh_gateway_connection_id.is_some(),
        )
        .map_err(|error| {
            format!(
                "{}: {error}",
                i18n.t("modals.new_connection.remote_desktop_proxy_failed")
            )
        })?
    } else {
        None
    };
    let profile = RemoteDesktopConnectionProfile {
        pre_connect_command: saved.pre_connect_command.clone(),
        id: saved.id.clone(),
        label: saved.name,
        protocol: saved.protocol,
        endpoint: RemoteDesktopEndpoint::new(saved.host, saved.port),
        transport_endpoint: None,
        shared_folder: None,
        shared_folder_writable: false,
        socks_proxy,
        username: saved.username,
        domain: saved.domain,
        credential_ref: saved.credential_ref,
        read_only: saved.read_only,
        session_options: saved.session_options,
    };
    Ok(Some(SavedDesktopOpen::Launch {
        profile,
        password,
        gateway: saved.ssh_gateway_connection_id,
    }))
}
