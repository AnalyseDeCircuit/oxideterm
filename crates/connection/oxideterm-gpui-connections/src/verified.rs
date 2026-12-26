// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use crate::{
    form_state::TerminalLaunchOrigin, launch::*, standalone::StandaloneConnectionRegistry,
    views::ConnectionsViews,
};
use oxideterm_connections::{ConnectionStore, ConnectionTerminalOptions};
use oxideterm_et::EtBootstrapContext;
use oxideterm_i18n::I18n;
use oxideterm_mosh::MoshBootstrapContext;
use oxideterm_session_adapter::managed_key_resolver_from_store;
use oxideterm_ssh::{NodeId, SshConfig, SshConnectionRegistry};
use oxideterm_terminal::{EtTerminalConfig, MoshTerminalConfig};
use std::{path::PathBuf, sync::Arc};

pub enum VerifiedLaunch {
    Temporary,
    Manual {
        options: SshTerminalConnectionOptions,
        attempt: Option<String>,
        discovery: bool,
    },
    Saved {
        preflight_attempt_id: Option<String>,
        origin: TerminalLaunchOrigin,
        id: String,
        auth_save_target: Option<crate::saved_auth::SavedAuthSaveTarget>,
        open_sftp_on_connect: bool,
    },
    DrillDown {
        parent_id: NodeId,
        saved_prefix_count: usize,
        saved_connection_id: Option<String>,
        terminal_options: SshTerminalConnectionOptions,
    },
    Test,
    TestStandaloneSftp,
}
pub enum TerminalConfig {
    Mosh(MoshTerminalConfig),
    Et(EtTerminalConfig),
}
pub struct VerifiedTransport {
    pub title: String,
    pub config: TerminalConfig,
    pub terminal: ConnectionTerminalOptions,
    pub attempt: String,
    pub origin: TerminalLaunchOrigin,
    pub saved_profile_id: Option<String>,
    pub token: Option<String>,
}

pub struct LaunchRuntime<'a> {
    pub store: &'a ConnectionStore,
    pub registry: &'a SshConnectionRegistry,
    pub bootstrap: &'a dyn Fn(
        &gpui::App,
    ) -> (
        Arc<dyn oxideterm_ssh::SshPromptHandler>,
        Arc<tokio::runtime::Runtime>,
    ),
    pub mosh_sessions: &'a Arc<oxideterm_mosh::MoshPluginSessions>,
    pub et_sessions: &'a Arc<oxideterm_et::EtPluginSessions>,
    pub sftp_runtime: &'a tokio::runtime::Runtime,
    pub i18n: &'a I18n,
}
pub enum Transport {
    Mosh,
    Et,
}
pub enum LaunchTarget {
    Ssh(SshConfig, String, VerifiedLaunch),
    Terminal(VerifiedTransport),
    Cancelled,
    Sftp(crate::preflight::ExistingSftpSurface),
    MissingPlugin {
        intent: SshConnectionIntent,
        id: &'static str,
        name: &'static str,
        notify: bool,
    },
    Rejected {
        intent: SshConnectionIntent,
        reason: &'static str,
    },
}
impl ConnectionsViews {
    pub fn verified_launch(
        &self,
        config: SshConfig,
        title: String,
        intent: SshConnectionIntent,
        env: LaunchRuntime<'_>,
        standalone: &mut StandaloneConnectionRegistry,
        executable: impl FnOnce(Transport, &gpui::App) -> Option<PathBuf>,
        ended: impl FnOnce(&str) -> bool,
        existing: impl FnOnce(&str) -> bool,
        cx: &mut gpui::App,
    ) -> Option<LaunchTarget> {
        let launch = match intent {
            SshConnectionIntent::ConnectTemporary => {
                self.flow
                    .update(cx, |flow, cx| flow.clear_host_key_challenge(cx));
                VerifiedLaunch::Temporary
            }
            SshConnectionIntent::Connect(mut options) => {
                let discovery = config.discovery_origin.is_some();
                if discovery {
                    self.session_manager
                        .update(cx, |manager, cx| manager.set_status(None, cx));
                }
                let attempt = options.preflight_attempt_id.take();
                VerifiedLaunch::Manual {
                    options,
                    attempt,
                    discovery,
                }
            }
            SshConnectionIntent::ConnectSaved {
                preflight_attempt_id,
                origin,
                id,
                auth_save_target,
                open_sftp_on_connect,
            } => {
                self.finish_verified_saved_form(preflight_attempt_id.as_deref(), cx);
                VerifiedLaunch::Saved {
                    preflight_attempt_id,
                    origin,
                    id,
                    auth_save_target,
                    open_sftp_on_connect,
                }
            }
            SshConnectionIntent::Mosh(options) => {
                let Some(executable) = executable(Transport::Mosh, cx) else {
                    return Some(LaunchTarget::MissingPlugin {
                        intent: SshConnectionIntent::Mosh(options),
                        id: "com.oxideterm.terminal.mosh",
                        name: "Mosh",
                        notify: false,
                    });
                };
                let token = options.public_mcp_open_token.clone();
                let attempt = options.runtime_connection_attempt_id.clone();
                if attempt
                    .as_deref()
                    .is_some_and(|id| !standalone.is_connecting_attempt(id))
                {
                    return None;
                }
                if token.as_deref().is_some_and(ended) {
                    if let Some(id) = &attempt {
                        standalone.remove_attempt(id);
                    }
                    return None;
                }
                self.finish_verified_saved_form(attempt.as_deref(), cx);
                let origin = options.origin;
                let launch = options.into_verified_terminal(config);
                let (prompt, runtime) = (env.bootstrap)(cx);
                let bootstrap_context = MoshBootstrapContext {
                    registry: env.registry.clone(),
                    prompt_handler: Some(prompt),
                    managed_key_resolver: Some(managed_key_resolver_from_store(env.store)),
                };
                let terminal_config = MoshTerminalConfig {
                    executable,
                    plugin_sessions: env.mosh_sessions.clone(),
                    title: title.clone(),
                    bootstrap: launch.bootstrap,
                    bootstrap_context,
                    prediction: launch.prediction,
                    task_runtime: runtime,
                };
                return Some(LaunchTarget::Terminal(VerifiedTransport {
                    title,
                    config: TerminalConfig::Mosh(terminal_config),
                    terminal: launch.terminal,
                    attempt: attempt?,
                    origin,
                    saved_profile_id: launch.saved_profile_id,
                    token,
                }));
            }
            SshConnectionIntent::Et(options) => {
                let Some(attempt) = options.runtime_connection_attempt_id.as_deref() else {
                    return Some(LaunchTarget::Rejected {
                        intent: SshConnectionIntent::Et(options),
                        reason: "The Eternal Terminal connection attempt is unavailable",
                    });
                };
                if !standalone.is_connecting_attempt(attempt) {
                    return Some(LaunchTarget::Rejected {
                        intent: SshConnectionIntent::Et(options),
                        reason: "The Eternal Terminal connection attempt was cancelled",
                    });
                }
                if options.public_mcp_open_token.as_deref().is_some_and(ended) {
                    standalone.remove_attempt(attempt);
                    return Some(LaunchTarget::Cancelled);
                }
                let Some(executable) = executable(Transport::Et, cx) else {
                    return Some(LaunchTarget::MissingPlugin {
                        intent: SshConnectionIntent::Et(options),
                        id: "com.oxideterm.terminal.et",
                        name: "Eternal Terminal",
                        notify: true,
                    });
                };
                let attempt = attempt.to_owned();
                self.finish_verified_saved_form(Some(&attempt), cx);
                let origin = options.origin;
                let launch = options.into_verified_terminal(config);
                let (prompt, runtime) = (env.bootstrap)(cx);
                let bootstrap_context = EtBootstrapContext {
                    registry: env.registry.clone(),
                    prompt_handler: Some(prompt),
                    managed_key_resolver: Some(managed_key_resolver_from_store(env.store)),
                };
                let terminal_config = EtTerminalConfig {
                    executable,
                    plugin_sessions: env.et_sessions.clone(),
                    title: title.clone(),
                    bootstrap: launch.bootstrap,
                    bootstrap_context,
                    disconnect_timeout_secs: launch.disconnect_timeout_secs,
                    tunnels: launch.tunnels,
                    reverse_tunnels: launch.reverse_tunnels,
                    env: Default::default(),
                    post_connect_command: launch.post_connect_command,
                    default_project_directory: launch.default_project_directory,
                    task_runtime: runtime,
                };
                return Some(LaunchTarget::Terminal(VerifiedTransport {
                    title,
                    config: TerminalConfig::Et(terminal_config),
                    terminal: launch.terminal,
                    attempt,
                    origin,
                    saved_profile_id: launch.saved_profile_id,
                    token: launch.public_mcp_open_token,
                }));
            }
            intent @ (SshConnectionIntent::StandaloneSftp { .. }
            | SshConnectionIntent::StandaloneSftpSecondary { .. }) => {
                return self
                    .flow
                    .update(cx, |flow, cx| {
                        flow.open_verified_sftp(
                            config,
                            title,
                            intent,
                            existing,
                            env.store,
                            env.registry.clone(),
                            env.sftp_runtime,
                            env.i18n,
                            cx,
                        )
                    })
                    .map(LaunchTarget::Sftp);
            }
            SshConnectionIntent::DrillDown {
                parent_id,
                saved_prefix_count,
                saved_connection_id,
                terminal_options,
            } => {
                self.flow
                    .update(cx, |flow, cx| flow.clear_host_key_challenge(cx));
                VerifiedLaunch::DrillDown {
                    parent_id,
                    saved_prefix_count,
                    saved_connection_id,
                    terminal_options,
                }
            }
            SshConnectionIntent::Test => VerifiedLaunch::Test,
            SshConnectionIntent::TestStandaloneSftp => VerifiedLaunch::TestStandaloneSftp,
        };
        Some(LaunchTarget::Ssh(config, title, launch))
    }
}
