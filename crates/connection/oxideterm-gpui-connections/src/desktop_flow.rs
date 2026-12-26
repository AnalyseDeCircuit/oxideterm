// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    discovery_form::authorize_discovery_form,
    form_state::{NewConnectionForm, NewConnectionSubmitAction},
    launch::*,
    preflight::SshPreflightPlan,
    standalone::{StandaloneConnectionLaunch, StandaloneConnectionRegistry},
    submission::*,
    views::ConnectionsViews,
};
use gpui::App;
use oxideterm_connections::{ConnectionStore, SavedConnection};
use oxideterm_i18n::I18n;
use oxideterm_session_adapter::managed_key_resolver_from_store;
use oxideterm_settings::PersistedSettings;
use oxideterm_ssh::{HostKeyStatus, NodeId, NodeRouter, SshConfig};

pub type Preflight = (SshConfig, String, SshConnectionIntent);
pub enum ProfileOpen {
    Connect(Preflight),
    Draft(NewConnectionForm),
    UnavailableCredential,
    Invalid(String),
    Missing,
}

pub enum TransportSecrets {
    Mosh(anyhow::Result<oxideterm_connections::SavedMoshProfileRuntimeSecrets>),
    Et(anyhow::Result<oxideterm_connections::SavedEtProfileRuntimeSecrets>),
}

pub fn saved_terminal(
    transport: TransportSecrets,
    store: &ConnectionStore,
    standalone: &mut StandaloneConnectionRegistry,
    id: &str,
    attempt: Option<String>,
    i18n: &I18n,
) -> ProfileOpen {
    let reconnect = attempt
        .as_deref()
        .and_then(|id| standalone.connection_id_for_attempt(id));
    let action = match transport {
        TransportSecrets::Mosh(load) => {
            match prepare_mosh_with_secrets(store, id, attempt.clone(), reconnect, i18n, load) {
                SavedMoshOpen::Connect(open) => {
                    return ProfileOpen::Connect((
                        open.config,
                        open.title,
                        SshConnectionIntent::Mosh(open.options),
                    ));
                }
                SavedMoshOpen::Missing => ProfileOpen::Missing,
                SavedMoshOpen::UnavailableCredential => ProfileOpen::UnavailableCredential,
                SavedMoshOpen::SupplyCredentials(draft) => ProfileOpen::Draft(draft),
            }
        }
        TransportSecrets::Et(load) => {
            match prepare_et_with_secrets(store, id, attempt.clone(), reconnect, i18n, load) {
                SavedEtOpen::Connect(open) => {
                    return ProfileOpen::Connect((
                        open.config,
                        open.title,
                        SshConnectionIntent::Et(open.options),
                    ));
                }
                SavedEtOpen::Missing => ProfileOpen::Missing,
                SavedEtOpen::Invalid(message) => ProfileOpen::Invalid(message),
                SavedEtOpen::SupplyCredentials(draft) => ProfileOpen::Draft(draft),
            }
        }
    };
    if let Some(attempt) = attempt {
        standalone.mark_attempt_error(&attempt);
    }
    action
}

pub fn discovery_preset(
    discovery: &oxideterm_discovery::DiscoveryService,
    mut form: NewConnectionForm,
    store: &ConnectionStore,
    settings: &PersistedSettings,
    i18n: &I18n,
) -> Result<Option<Preflight>, String> {
    if !authorize_discovery_form(discovery, &mut form, NewConnectionSubmitAction::Connect) {
        return Ok(None);
    }
    let intent = SshConnectionIntent::Connect(SshTerminalConnectionOptions::from_form(&form));
    let (config, title) = crate::conversion::build_ssh_config(
        &mut form,
        store,
        settings,
        i18n,
        crate::configuration::RuntimeSecretHandoff::Move,
    )?;
    Ok(Some((config, title, intent)))
}

impl ConnectionsViews {
    pub fn submit_desktop_form(
        &self,
        action: NewConnectionSubmitAction,
        discovery: &oxideterm_discovery::DiscoveryService,
        store: &mut ConnectionStore,
        settings: &PersistedSettings,
        i18n: &I18n,
        router: &NodeRouter,
        standalone: &StandaloneConnectionRegistry,
        cx: &mut App,
    ) -> Option<ConnectionSubmission> {
        self.flow.update(cx, |flow, cx| {
            if let Some(form) = flow.form.form.as_mut()
                && form.discovery_origin.is_some()
            {
                let valid = authorize_discovery_form(discovery, form, action);
                cx.notify();
                if !valid {
                    flow.set_form_feedback(
                        None,
                        Some(i18n.t("settings_view.discovery.stale_target")),
                        cx,
                    );
                    return None;
                }
            }
            flow.submit_form(
                action,
                store,
                settings,
                i18n,
                router,
                |id| match &standalone.record(id)?.launch {
                    StandaloneConnectionLaunch::RestoredRemoteDesktop { profile } => Some(profile),
                    _ => None,
                },
                cx,
            )
        })
    }

    pub fn join_saved_open(
        &self,
        profile: &SavedConnection,
        open_sftp: bool,
        lookup: impl FnOnce() -> Option<NodeId>,
        cx: &mut App,
    ) -> bool {
        self.flow.update(cx, |flow, _| {
            flow.join_saved_preflight(profile, open_sftp)
                || (flow.has_active_proxy_connect_run()
                    && lookup().is_some_and(|node| {
                        flow.join_saved_proxy_open(&profile.id, &node, open_sftp)
                    }))
        })
    }

    pub fn plan_terminal_open(
        &self,
        store: &ConnectionStore,
        config: SshConfig,
        title: String,
        mut intent: SshConnectionIntent,
        show_session_status: bool,
        i18n: &I18n,
        lookup: impl FnOnce(&SavedConnection) -> Option<NodeId>,
        cx: &mut App,
    ) -> Option<(
        Option<oxideterm_ssh::ConnectionTraceEvent>,
        Result<SshPreflightPlan, (String, bool)>,
    )> {
        let saved = match &intent {
            SshConnectionIntent::ConnectSaved { id, .. } => store.get(id),
            _ => None,
        };
        if let Some(profile) = saved
            && let SshConnectionIntent::ConnectSaved {
                open_sftp_on_connect,
                auth_save_target: None,
                ..
            } = &intent
            && self.join_saved_open(profile, *open_sftp_on_connect, || lookup(profile), cx)
        {
            return None;
        }
        let event = self.flow.update(cx, |flow, _| {
            flow.begin_terminal_preflight(&mut intent, &config, &title, i18n, saved)
        });
        let plan = self.flow.update(cx, |flow, cx| {
            flow.plan_preflight(config, title, intent, !show_session_status, i18n, cx)
        });
        if plan.is_err()
            && let Some(event) = &event
        {
            self.flow.update(cx, |flow, _| {
                flow.retire_terminal_preflight(&event.attempt_id)
            });
        }
        Some((event, plan))
    }

    pub fn send_preflight(
        &self,
        runtime: tokio::runtime::Handle,
        cancel: Option<tokio_util::sync::CancellationToken>,
        mut config: SshConfig,
        title: String,
        intent: SshConnectionIntent,
        missing: Option<String>,
        store: &ConnectionStore,
        i18n: &I18n,
        cx: &App,
    ) {
        let tx = self.flow.read(cx).ssh_worker_sender();
        if let Some(message) = missing {
            let host = config.host.clone();
            let port = config.port;
            let upstream_proxy = config.upstream_proxy.take();
            let _ = tx.send(SshConnectionWorkerResult::Preflight {
                config,
                upstream_proxy,
                title,
                intent,
                host,
                port,
                checked_hop: None,
                status: HostKeyStatus::Error { message },
            });
            return;
        }
        let cancel = match &intent {
            SshConnectionIntent::StandaloneSftp { owner, .. }
            | SshConnectionIntent::StandaloneSftpSecondary { owner, .. } => {
                self.flow.read(cx).sftp_cancellation(owner)
            }
            _ => cancel.unwrap_or_default(),
        };
        crate::workers::preflight(
            runtime,
            cancel,
            config,
            title,
            intent,
            tx,
            managed_key_resolver_from_store(store),
            i18n.clone(),
        );
    }
}

impl SshConnectionWorkerResult {
    pub fn discovery_prompt(&self) -> Option<String> {
        match self {
            SshConnectionWorkerResult::KeyboardInteractivePrompt {
                discovery_instance, ..
            }
            | SshConnectionWorkerResult::SecurityKeyPrompt {
                discovery_instance, ..
            }
            | SshConnectionWorkerResult::PasswordPrompt {
                discovery_instance, ..
            } => discovery_instance.clone(),
            _ => None,
        }
    }
}

use crate::prompts::HostKeyApproval;

impl ConnectionsViews {
    pub fn confirm_host_key(
        &self,
        persist: bool,
        i18n: &I18n,
        cx: &mut App,
    ) -> (
        Option<HostKeyApproval>,
        Option<(SshConnectionIntent, String)>,
    ) {
        let (result, failed_intent) = self.flow.update(cx, |flow, cx| {
            let intent = flow.host_key_challenge_intent();
            let approval = flow.accept_host_key(persist, i18n, cx);
            let failed_intent = match (&approval, intent) {
                (
                    None | Some(HostKeyApproval::Report(_)),
                    Some(intent @ SshConnectionIntent::Et(_)),
                ) => Some(intent),
                _ => None,
            };
            (approval, failed_intent)
        });
        let failed = failed_intent.map(|intent| {
            let message = match &result {
                Some(HostKeyApproval::Report(message)) => message.clone(),
                _ => i18n.t("sftp.standalone.route_host_key_unavailable"),
            };
            (intent, message)
        });
        (result, failed)
    }
}
impl SshConnectionIntent {
    pub fn restored_trace(
        &self,
        title: &str,
        config: &SshConfig,
        i18n: &I18n,
    ) -> Option<oxideterm_ssh::ConnectionTraceEvent> {
        Some(crate::preflight::terminal_preflight_event(
            self.saved_preflight_target()?,
            self.preflight_attempt_id()?.to_owned(),
            title.to_owned(),
            format!("{}@{}:{}", config.username, config.host, config.port),
            i18n.t("connections.trace.stage.preparing"),
        ))
    }
}

pub enum InteractiveRetry {
    Edit(String),
    Launch(Preflight),
}
pub fn interactive_retry(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    router: &NodeRouter,
    saved: Option<&str>,
    node: &NodeId,
    live: impl FnOnce() -> Option<(String, SshTerminalConnectionOptions)>,
) -> Option<InteractiveRetry> {
    use oxideterm_ssh::AuthMethod;
    // Launch as a manual connection, never through the saved-password or
    // reconnect path. The original profile and any shared transport stay intact.
    let (mut config, title, options) = if let Some(profile) = saved.and_then(|id| store.get(id)) {
        let Some(config) = oxideterm_session_adapter::ssh_config_from_saved_connection_with_auth(
            store,
            settings,
            profile,
            Some(AuthMethod::KeyboardInteractive),
        ) else {
            return Some(InteractiveRetry::Edit(profile.id.clone()));
        };
        let options = SshTerminalConnectionOptions {
            terminal: profile.options.ssh_terminal(),
            dedicated_new_terminal_connection: profile.options.dedicated_new_terminal_connection,
            sftp_on_connect_policy: profile.options.sftp_on_connect_policy(),
            ssh_tools: profile.options.ssh_tools,
            ssh_channel_strategy: profile.options.ssh_channel_strategy,
            ..Default::default()
        };
        (config, profile.name.clone(), options)
    } else {
        let snapshot = router.node_runtime_snapshot(node)?;
        if snapshot.parent_id.is_some() || snapshot.config.discovery_origin.is_some() {
            return None;
        }
        let (title, mut options) = live()?;
        options.ssh_tools = snapshot.config.ssh_tools;
        (snapshot.config, title, options)
    };
    if config
        .proxy_chain
        .as_ref()
        .is_some_and(|chain| !chain.is_empty())
    {
        return None;
    }
    config.auth = AuthMethod::KeyboardInteractive;
    config.totp = None;
    config.pre_connect_completed = false;
    config.trust_host_key = None;
    config.host_key_replacement = None;
    Some(InteractiveRetry::Launch((
        config,
        title,
        SshConnectionIntent::Connect(options),
    )))
}
