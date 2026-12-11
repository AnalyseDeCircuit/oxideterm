// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Batch-connect policy for saved groups. A group connect may not depend on
//! single-slot interactive state (the shared connection form, the host-key and
//! auth dialogs, the proxy route plan lock), so every member is planned
//! statically: anything that could prompt is skipped and reported by name.

use super::*;
use oxideterm_connections::{
    ConnectionStore, SavedAuth, SavedConnection, SecretString, StandaloneSftpTransferMode,
};
use oxideterm_i18n::I18n;
use oxideterm_remote_desktop::RemoteDesktopConnectionProfile;
use oxideterm_settings::PersistedSettings;
use oxideterm_ssh::{AuthMethod, KnownHostsSnapshot, SshConfig, list_known_hosts};
use std::collections::HashSet;

use crate::launch::{EtConnectionOptions, MoshConnectionOptions};
use crate::profiles::{SavedSshOpen, prepare_saved_ssh_open};
use crate::submission::{
    SavedDesktopOpen, SavedEtOpen, SavedMoshOpen, prepare_saved_desktop_open,
    prepare_saved_et_open, prepare_saved_mosh_open,
};

/// Host endpoints preflight already trusts. A batch member outside this index
/// could raise the single-slot host-key confirmation dialog, so it is planned
/// as a skip; users connect such hosts once individually.
pub struct KnownHostsIndex {
    endpoints: HashSet<(String, u16)>,
}

impl KnownHostsIndex {
    pub fn load() -> Self {
        // Read failures fall back to an empty index: a group connect then
        // skips preflight-gated members instead of risking host-key prompts.
        Self::from_snapshot(list_known_hosts().ok())
    }

    pub fn from_snapshot(snapshot: Option<KnownHostsSnapshot>) -> Self {
        let endpoints = snapshot
            .map(|snapshot| {
                snapshot
                    .entries
                    .into_iter()
                    // Pattern, hashed, and marked (`@revoked`, `@cert-authority`)
                    // entries cannot satisfy a plain trusted endpoint lookup.
                    .filter(|entry| entry.can_remove)
                    .filter_map(|entry| Some((entry.host.to_lowercase(), entry.port?)))
                    .collect()
            })
            .unwrap_or_default();
        Self { endpoints }
    }

    fn trusts(&self, host: &str, port: u16) -> bool {
        self.endpoints.contains(&(host.to_lowercase(), port))
    }
}

pub enum GroupConnectDecision {
    /// The member opens without any interactive prompt. Launch data was
    /// prepared here once, so the executor must not re-read secrets.
    Open(GroupConnectLaunch),
    /// A live terminal for the member may exist; the executor focuses it or
    /// records the member as skipped. Covers password-gated profiles and
    /// routed profiles, whose cold start needs the single-slot route plan.
    ReuseOrSkip {
        id: String,
        name: String,
        connection: SavedConnection,
        open_sftp_on_connect: bool,
    },
    /// The member would need a prompt or a single-slot resource, so it is
    /// reported in the batch summary instead of opening.
    Skip { name: String },
}

pub enum GroupConnectLaunch {
    Ssh {
        id: String,
        config: SshConfig,
        title: String,
        open_sftp_on_connect: bool,
    },
    Mosh {
        config: SshConfig,
        title: String,
        options: MoshConnectionOptions,
    },
    Et {
        config: SshConfig,
        title: String,
        options: EtConnectionOptions,
    },
    Desktop {
        profile: RemoteDesktopConnectionProfile,
        /// Zeroizing secret owner prepared once for the executor.
        password: Option<SecretString>,
    },
    SftpExisting {
        id: String,
        title: String,
        path: Option<String>,
    },
    /// Families whose single-row open path is already prompt-free (serial,
    /// telnet, local terminal, container, plugin) run through it unchanged.
    Plain(SessionManagerOpenTarget),
}

pub fn plan_group_connect(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    i18n: &I18n,
    group: &str,
    known_hosts: &KnownHostsIndex,
    has_live_sftp_session: &dyn Fn(&str) -> bool,
) -> Vec<GroupConnectDecision> {
    session_targets_in_group(store, group)
        .into_iter()
        .map(|target| {
            plan_member(
                store,
                settings,
                i18n,
                target,
                known_hosts,
                has_live_sftp_session,
            )
        })
        .collect()
}

fn plan_member(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    i18n: &I18n,
    target: SessionManagerOpenTarget,
    known_hosts: &KnownHostsIndex,
    has_live_sftp_session: &dyn Fn(&str) -> bool,
) -> GroupConnectDecision {
    use SessionManagerOpenTarget as Target;
    match target {
        Target::Connection(id) => plan_ssh_member(store, settings, &id, known_hosts),
        Target::Mosh(id) => plan_mosh_member(store, &id, i18n, known_hosts),
        Target::Et(id) => plan_et_member(store, &id, i18n, known_hosts),
        Target::RemoteDesktop(id) => plan_desktop_member(store, settings, &id, i18n),
        Target::StandaloneSftp(id) => plan_sftp_member(store, &id, has_live_sftp_session),
        // The shared FTP connection form is a single slot: a second batch
        // member would replace the first draft and cancel its connect task.
        Target::Ftp(id) => GroupConnectDecision::Skip {
            name: store
                .get_ftp_profile(&id)
                .map_or_else(|| id.clone(), |profile| profile.name.clone()),
        },
        // Remaining families (serial, BLE, local terminal, telnet, container,
        // plugin) open through their prompt-free single-row paths.
        target => GroupConnectDecision::Open(GroupConnectLaunch::Plain(target)),
    }
}

fn plan_ssh_member(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    id: &str,
    known_hosts: &KnownHostsIndex,
) -> GroupConnectDecision {
    let Some(connection) = store.get(id).cloned() else {
        // Saved rows can outlive an external store update.
        return GroupConnectDecision::Skip {
            name: id.to_owned(),
        };
    };
    let open_sftp_on_connect = connection.options.ssh_tools.sftp
        && connection
            .options
            .resolves_open_sftp_on_connect(settings.sftp.auto_open_on_connect);
    if saved_ssh_uses_route_lock(&connection) {
        // Routed profiles serialize through the single-slot route plan; a cold
        // start inside a batch would fail with CHAIN_LOCK_BUSY, so only an
        // already live terminal may be reused.
        return GroupConnectDecision::ReuseOrSkip {
            id: id.to_owned(),
            name: connection.name.clone(),
            open_sftp_on_connect,
            connection,
        };
    }
    if !known_hosts.trusts(&connection.host, connection.port) {
        // Hosts outside the plain known_hosts index (first-time, hashed, or
        // revoked) cannot cold-start without risking the host-key modal, but an
        // already-live terminal can still be focused.
        return GroupConnectDecision::ReuseOrSkip {
            id: id.to_owned(),
            name: connection.name.clone(),
            open_sftp_on_connect,
            connection,
        };
    }
    match prepare_saved_ssh_open(store, settings, id, false) {
        Some((SavedSshOpen::Connect { config, title }, open_sftp_on_connect)) => {
            if ssh_config_prompts_at_runtime(store, &config) {
                GroupConnectDecision::Skip {
                    name: connection.name.clone(),
                }
            } else {
                GroupConnectDecision::Open(GroupConnectLaunch::Ssh {
                    id: id.to_owned(),
                    config,
                    title,
                    open_sftp_on_connect,
                })
            }
        }
        Some((SavedSshOpen::Authenticate(connection), open_sftp_on_connect)) => {
            // The password modal cannot be batch-opened; a live terminal for
            // this exact saved route is focused instead.
            GroupConnectDecision::ReuseOrSkip {
                id: id.to_owned(),
                name: connection.name.clone(),
                connection,
                open_sftp_on_connect,
            }
        }
        Some((SavedSshOpen::MissingLoginCredential, _)) => GroupConnectDecision::Skip {
            name: connection.name.clone(),
        },
        None => GroupConnectDecision::Skip {
            name: connection.name.clone(),
        },
    }
}

/// Routed members hold the window-global route plan while they connect, so a
/// batch cannot cold-start them. ProxyCommand members embed the route in the
/// transport and stay batch-safe.
fn saved_ssh_uses_route_lock(connection: &SavedConnection) -> bool {
    connection.proxy_command.is_none()
        && (!connection.proxy_chain.is_empty() || connection.options.jump_host.is_some())
}

fn plan_mosh_member(
    store: &ConnectionStore,
    id: &str,
    i18n: &I18n,
    known_hosts: &KnownHostsIndex,
) -> GroupConnectDecision {
    let Some(profile) = store.get_mosh_profile(id) else {
        return GroupConnectDecision::Skip {
            name: id.to_owned(),
        };
    };
    let name = profile.name.clone();
    // Embedded routes authenticate each hop and challenge each hop host key,
    // so only hop-less members stay batch-safe.
    if !profile.proxy_chain.is_empty() || !known_hosts.trusts(&profile.host, profile.ssh_port) {
        return GroupConnectDecision::Skip { name };
    }
    match prepare_saved_mosh_open(store, id, None, None, i18n) {
        SavedMoshOpen::Connect(open) if !ssh_config_prompts_at_runtime(store, &open.config) => {
            GroupConnectDecision::Open(GroupConnectLaunch::Mosh {
                config: open.config,
                title: open.title,
                options: open.options,
            })
        }
        _ => GroupConnectDecision::Skip { name },
    }
}

fn plan_et_member(
    store: &ConnectionStore,
    id: &str,
    i18n: &I18n,
    known_hosts: &KnownHostsIndex,
) -> GroupConnectDecision {
    let Some(profile) = store.get_et_profile(id) else {
        return GroupConnectDecision::Skip {
            name: id.to_owned(),
        };
    };
    let name = profile.name.clone();
    // Standalone ET jump hosts add a second SSH route with its own host-key
    // challenge and auth path; keep plain members only.
    if profile.jumphost.is_some()
        || !profile.proxy_chain.is_empty()
        || !known_hosts.trusts(&profile.host, profile.ssh_port)
    {
        return GroupConnectDecision::Skip { name };
    }
    match prepare_saved_et_open(store, id, None, None, i18n) {
        SavedEtOpen::Connect(open) if !ssh_config_prompts_at_runtime(store, &open.config) => {
            GroupConnectDecision::Open(GroupConnectLaunch::Et {
                config: open.config,
                title: open.title,
                options: open.options,
            })
        }
        _ => GroupConnectDecision::Skip { name },
    }
}

fn plan_desktop_member(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    id: &str,
    i18n: &I18n,
) -> GroupConnectDecision {
    let Some(profile) = store.get_remote_desktop_profile(id) else {
        return GroupConnectDecision::Skip {
            name: id.to_owned(),
        };
    };
    let name = profile.name.clone();
    // An SSH gateway would start a saved SSH connection (runtime auth prompts
    // and the shared chain lock); gateway desktops connect one by one.
    if profile.ssh_gateway_connection_id.is_some() {
        return GroupConnectDecision::Skip { name };
    }
    match prepare_saved_desktop_open(store, settings, id, i18n) {
        Ok(Some(SavedDesktopOpen::Launch {
            profile,
            password,
            gateway: None,
        })) => GroupConnectDecision::Open(GroupConnectLaunch::Desktop { profile, password }),
        _ => GroupConnectDecision::Skip { name },
    }
}

fn plan_sftp_member(
    store: &ConnectionStore,
    id: &str,
    has_live_sftp_session: &dyn Fn(&str) -> bool,
) -> GroupConnectDecision {
    let Some(profile) = store.get_standalone_sftp_profile(id) else {
        return GroupConnectDecision::Skip {
            name: id.to_owned(),
        };
    };
    let name = profile.name.clone();
    // A cold start runs SSH preflight (host-key dialog risk); an already
    // connected LocalRemote session only reopens its surface. RemoteRemote
    // pairs stage a flow-owned pair launch, which is not batch-safe.
    if has_live_sftp_session(id)
        && matches!(
            profile.transfer_mode,
            StandaloneSftpTransferMode::LocalRemote
        )
    {
        return GroupConnectDecision::Open(GroupConnectLaunch::SftpExisting {
            id: id.to_owned(),
            title: profile.name.clone(),
            path: profile.initial_remote_path.clone(),
        });
    }
    GroupConnectDecision::Skip { name }
}

/// True when the resolved route can still ask the user for input during the
/// handshake: keyboard-interactive, a Kerberos fallback to a prompting
/// method, a shared login whose underlying credential prompts, or a missing
/// password on any hop.
fn ssh_config_prompts_at_runtime(store: &ConnectionStore, config: &SshConfig) -> bool {
    auth_method_prompts(store, &config.auth)
        || config
            .proxy_chain
            .as_deref()
            .is_some_and(|hops| hops.iter().any(|hop| auth_method_prompts(store, &hop.auth)))
}

fn auth_method_prompts(store: &ConnectionStore, auth: &AuthMethod) -> bool {
    match auth {
        AuthMethod::Password { prompt: true, .. } | AuthMethod::KeyboardInteractive => true,
        AuthMethod::KerberosPreferred { fallback, .. } => auth_method_prompts(store, fallback),
        // Shared credentials resolve their secret at the handshake; only the
        // underlying saved credential decides whether a prompt can appear.
        AuthMethod::Shared(shared) => store
            .ssh_login_credential(shared.credential_id())
            .is_some_and(|credential| saved_auth_prompts(&credential.auth)),
        _ => false,
    }
}

fn saved_auth_prompts(auth: &SavedAuth) -> bool {
    match auth {
        SavedAuth::KeyboardInteractive => true,
        // Mirrors SharedLoginAuth::resolve: without a stored secret the
        // handshake falls back to an interactive password prompt.
        SavedAuth::Password {
            empty_password: false,
            keychain_id: None,
            plaintext_password: None,
        } => true,
        // Nested shared and Kerberos credentials resolve to a clean error,
        // not a prompt, so they cannot make a batch interactive.
        _ => false,
    }
}
