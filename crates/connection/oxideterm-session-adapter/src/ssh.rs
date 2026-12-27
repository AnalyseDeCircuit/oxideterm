// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use oxideterm_connections::{
    ConnectionStore, ConnectionX11ForwardingMode, ConnectionX11ForwardingOptions, SSH_CONFIG_TAG,
    SSH_PROXY_COMMAND_TAG, SavedAuth, SavedConnection, SavedConnectionRuntimeSecrets,
    SavedStandaloneSftpEndpointRuntimeSecrets, SavedStandaloneSftpProfileRuntimeSecrets,
    SavedUpstreamProxyAuth, SavedUpstreamProxyPolicy, SecretString, StandaloneSftpEndpoint,
    StandaloneSftpProfile, resolve_proxy_command, resolve_ssh_config_alias,
};
use oxideterm_settings::PersistedSettings;
use oxideterm_ssh::{
    AuthMethod, ProxyCommandConfig, ProxyHopConfig, SshConfig, UpstreamProxyAuth,
    UpstreamProxyConfig, UpstreamProxyProtocol, X11ForwardPolicy,
};

use crate::{auth_method_from_saved_auth, upstream_proxy_config_from_saved_policy};

pub fn terminal_open_identity(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    conn: &SavedConnection,
) -> Option<oxideterm_connections::SavedSshIdentity> {
    store.terminal_open_identity(
        conn,
        (
            &settings.network.upstream_proxy,
            settings.ssh_config.allow_proxy_command,
        ),
    )
}

pub fn ssh_config_from_saved_connection(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    conn: &SavedConnection,
) -> Option<SshConfig> {
    ssh_config_from_saved_connection_with_auth(store, settings, conn, None)
}

pub fn ssh_config_from_saved_connection_with_auth(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    conn: &SavedConnection,
    auth_override: Option<AuthMethod>,
) -> Option<SshConfig> {
    // An unsaved UI password can move directly into runtime auth after metadata persistence.
    let auth = auth_override.or_else(|| auth_method_from_saved_auth(store, &conn.auth))?;
    let proxy_command = proxy_command_from_saved_connection(store, settings, conn, None);
    let proxy_chain = if proxy_command.is_some() {
        Vec::new()
    } else if conn.proxy_chain.is_empty() {
        legacy_jump_host_proxy_chain(store, conn)?
    } else {
        proxy_chain_config_from_saved_connection(store, conn)?
    };
    let upstream_proxy = if proxy_command.is_some() {
        None
    } else {
        // A configured proxy that cannot be hydrated must stop materialization
        // instead of silently turning into a direct connection.
        upstream_proxy_config_from_saved_policy(store, settings, &conn.upstream_proxy).ok()?
    };
    let mut config = SshConfig {
        ssh_tools: conn.options.ssh_tools,
        host_tool_preferences: (
            Some(conn.id.clone()),
            conn.options.host_tool_overrides.clone(),
        ),
        totp: store.totp_binding(conn.options.totp_credential_id.as_deref()),
        host: conn.host.clone(),
        port: conn.port,
        username: conn.username.clone(),
        auth,
        timeout_secs: conn.options.effective_connect_timeout_seconds(),
        keep_alive_interval_secs: conn.options.effective_keep_alive_interval_seconds(),
        keep_alive_count_max: conn.options.effective_keep_alive_count_max(),
        proxy_chain: (!proxy_chain.is_empty()).then_some(proxy_chain),
        upstream_proxy,
        proxy_command,
        agent_forwarding: !conn
            .options
            .ssh_channel_strategy
            .requires_dedicated_consumers()
            && conn.options.agent_forwarding,
        identity_agent: conn.options.identity_agent.clone(),
        agent_forwarding_socket: conn.options.agent_forwarding_socket.clone(),
        legacy_ssh_compatibility: conn.options.legacy_ssh_compatibility,
        ssh_channel_strategy: conn.options.ssh_channel_strategy,
        ssh_algorithms: conn.options.effective_ssh_algorithms(),
        x11_forwarding: (!conn
            .options
            .ssh_channel_strategy
            .requires_dedicated_consumers())
        .then(|| x11_forward_policy(conn.options.x11_forwarding))
        .flatten(),
        strict_host_key_checking: true,
        post_connect_command: conn.post_connect_command().map(ToOwned::to_owned),
        default_project_directory: conn.default_project_directory().map(ToOwned::to_owned),
        pre_connect_command: conn.options.pre_connect_command.clone(),
        disable_remote_env_detection: conn.options.disable_remote_env_detection,
        ..SshConfig::default()
    };
    config.apply_import_policy(conn.ssh_import_policy().as_deref());
    config.saved_open_identity = terminal_open_identity(store, settings, conn);
    crate::login::bind_shell_login(&mut config, conn, settings);
    Some(config.bind_shared_login_route(store, conn))
}

pub fn ssh_config_from_saved_connection_with_runtime_secrets(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    conn: &SavedConnection,
    mut runtime_secrets: SavedConnectionRuntimeSecrets,
    auth_override: Option<AuthMethod>,
) -> Option<SshConfig> {
    if auth_override.is_some() && runtime_secrets.auth.is_some() {
        // A target auth value must have exactly one runtime owner.
        return None;
    }
    if runtime_secrets.proxy_chain.len() != conn.proxy_chain.len() {
        return None;
    }
    let auth = match auth_override {
        Some(auth) => auth,
        None => auth_method_from_saved_auth_with_runtime_secret(
            store,
            &conn.auth,
            runtime_secrets.auth.take(),
        )?,
    };
    let proxy_command = proxy_command_from_saved_connection(
        store,
        settings,
        conn,
        runtime_secrets.proxy_command.take(),
    );
    let proxy_chain = if proxy_command.is_some() {
        Vec::new()
    } else if conn.proxy_chain.is_empty() {
        legacy_jump_host_proxy_chain(store, conn)?
    } else {
        conn.proxy_chain
            .iter()
            .zip(runtime_secrets.proxy_chain)
            .map(|(hop, secret)| {
                Some(ProxyHopConfig {
                    totp: store.totp_binding(hop.totp_credential_id.as_deref()),
                    host: hop.host.clone(),
                    port: hop.port,
                    username: hop.username.clone(),
                    auth: auth_method_from_saved_auth_with_runtime_secret(
                        store, &hop.auth, secret,
                    )?,
                    agent_forwarding: hop.agent_forwarding,
                    identity_agent: hop.identity_agent.clone(),
                    agent_forwarding_socket: hop.agent_forwarding_socket.clone(),
                    legacy_ssh_compatibility: hop.legacy_ssh_compatibility,
                    ssh_algorithms: hop.ssh_algorithms.clone(),
                    strict_host_key_checking: true,
                    trust_host_key: None,
                    expected_host_key_fingerprint: None,
                })
            })
            .collect::<Option<Vec<_>>>()?
    };
    let upstream_proxy = if proxy_command.is_some() {
        None
    } else {
        upstream_proxy_from_saved_policy_with_runtime_secret(
            store,
            settings,
            &conn.upstream_proxy,
            runtime_secrets.upstream_proxy.take(),
        )?
    };
    let mut config = SshConfig {
        ssh_tools: conn.options.ssh_tools,
        host_tool_preferences: (
            Some(conn.id.clone()),
            conn.options.host_tool_overrides.clone(),
        ),
        totp: store.totp_binding(conn.options.totp_credential_id.as_deref()),
        host: conn.host.clone(),
        port: conn.port,
        username: conn.username.clone(),
        auth,
        timeout_secs: conn.options.effective_connect_timeout_seconds(),
        keep_alive_interval_secs: conn.options.effective_keep_alive_interval_seconds(),
        keep_alive_count_max: conn.options.effective_keep_alive_count_max(),
        proxy_chain: (!proxy_chain.is_empty()).then_some(proxy_chain),
        upstream_proxy,
        proxy_command,
        agent_forwarding: !conn
            .options
            .ssh_channel_strategy
            .requires_dedicated_consumers()
            && conn.options.agent_forwarding,
        identity_agent: conn.options.identity_agent.clone(),
        agent_forwarding_socket: conn.options.agent_forwarding_socket.clone(),
        legacy_ssh_compatibility: conn.options.legacy_ssh_compatibility,
        ssh_channel_strategy: conn.options.ssh_channel_strategy,
        ssh_algorithms: conn.options.effective_ssh_algorithms(),
        x11_forwarding: (!conn
            .options
            .ssh_channel_strategy
            .requires_dedicated_consumers())
        .then(|| x11_forward_policy(conn.options.x11_forwarding))
        .flatten(),
        strict_host_key_checking: true,
        post_connect_command: conn.post_connect_command().map(ToOwned::to_owned),
        default_project_directory: conn.default_project_directory().map(ToOwned::to_owned),
        pre_connect_command: conn.options.pre_connect_command.clone(),
        disable_remote_env_detection: conn.options.disable_remote_env_detection,
        ..SshConfig::default()
    };
    config.apply_import_policy(conn.ssh_import_policy().as_deref());
    config.saved_open_identity = terminal_open_identity(store, settings, conn);
    crate::login::bind_shell_login(&mut config, conn, settings);
    Some(config.bind_shared_login_route(store, conn))
}

/// Materializes one independent SFTP endpoint without assigning NodeRouter ownership.
pub fn ssh_config_from_standalone_sftp_profile_with_runtime_secrets(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    profile: &StandaloneSftpProfile,
    mut runtime_secrets: SavedStandaloneSftpProfileRuntimeSecrets,
    auth_override: Option<AuthMethod>,
) -> Option<SshConfig> {
    if let Some(endpoint) = &profile.secondary_endpoint {
        store
            .validate_ssh_login_route(&endpoint.auth, &endpoint.proxy_chain)
            .ok()?;
    }
    let primary = StandaloneSftpEndpoint {
        host: profile.host.clone(),
        port: profile.port,
        username: profile.username.clone(),
        auth: profile.auth.clone(),
        connect_timeout_seconds: profile.connect_timeout_seconds,
        proxy_chain: profile.proxy_chain.clone(),
        upstream_proxy: profile.upstream_proxy.clone(),
        proxy_command: profile.proxy_command.clone(),
        identity_agent: profile.identity_agent.clone(),
        legacy_ssh_compatibility: profile.legacy_ssh_compatibility,
        ssh_algorithms: profile.ssh_algorithms.clone(),
        initial_remote_path: profile.initial_remote_path.clone(),
    };
    let primary_secrets = SavedStandaloneSftpEndpointRuntimeSecrets {
        auth: runtime_secrets.auth.take(),
        proxy_chain: std::mem::take(&mut runtime_secrets.proxy_chain),
        upstream_proxy: runtime_secrets.upstream_proxy.take(),
        proxy_command: runtime_secrets.proxy_command.take(),
    };
    let mut config = ssh_config_from_standalone_sftp_endpoint_with_runtime_secrets(
        store,
        settings,
        &profile.name,
        &primary,
        primary_secrets,
        auth_override,
    )?;
    // The gate belongs to the whole profile launch, not to either endpoint's
    // transport, so it travels on the primary config only.
    config.pre_connect_command = profile.pre_connect_command.clone();
    Some(config.bind_standalone_sftp_login_route(profile, false))
}

/// Materializes one endpoint of a standalone SFTP profile without NodeRouter ownership.
pub fn ssh_config_from_standalone_sftp_endpoint_with_runtime_secrets(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    profile_name: &str,
    endpoint: &StandaloneSftpEndpoint,
    mut runtime_secrets: SavedStandaloneSftpEndpointRuntimeSecrets,
    auth_override: Option<AuthMethod>,
) -> Option<SshConfig> {
    store
        .validate_ssh_login_route(&endpoint.auth, &endpoint.proxy_chain)
        .ok()?;
    if auth_override.as_ref().is_some_and(|auth| {
        auth.shared_login_credential().is_some() || runtime_secrets.auth.is_some()
    }) {
        return None;
    }
    if runtime_secrets.proxy_chain.len() != endpoint.proxy_chain.len() {
        return None;
    }
    let auth = match auth_override {
        Some(auth) => auth,
        None => auth_method_from_saved_auth_with_runtime_secret(
            store,
            &endpoint.auth,
            runtime_secrets.auth.take(),
        )?,
    };
    let proxy_command = endpoint.proxy_command.as_ref().map(|saved_command| {
        if !settings.ssh_config.allow_proxy_command {
            return ProxyCommandConfig::AuthorizationRequired;
        }
        let command = runtime_secrets
            .proxy_command
            .take()
            .or_else(|| store.get_saved_proxy_command(saved_command).ok());
        command.map_or(ProxyCommandConfig::Unavailable, |command| {
            proxy_command_from_value(
                true,
                command,
                profile_name,
                &endpoint.host,
                Some(&endpoint.username),
                Some(endpoint.port),
            )
        })
    });
    let proxy_chain = if proxy_command.is_some() {
        Vec::new()
    } else {
        endpoint
            .proxy_chain
            .iter()
            .zip(runtime_secrets.proxy_chain)
            .map(|(hop, secret)| {
                Some(ProxyHopConfig {
                    totp: store.totp_binding(hop.totp_credential_id.as_deref()),
                    host: hop.host.clone(),
                    port: hop.port,
                    username: hop.username.clone(),
                    auth: auth_method_from_saved_auth_with_runtime_secret(
                        store, &hop.auth, secret,
                    )?,
                    agent_forwarding: hop.agent_forwarding,
                    identity_agent: hop.identity_agent.clone(),
                    agent_forwarding_socket: hop.agent_forwarding_socket.clone(),
                    legacy_ssh_compatibility: hop.legacy_ssh_compatibility,
                    ssh_algorithms: hop.ssh_algorithms.clone(),
                    strict_host_key_checking: true,
                    trust_host_key: None,
                    expected_host_key_fingerprint: None,
                })
            })
            .collect::<Option<Vec<_>>>()?
    };
    let upstream_proxy = if proxy_command.is_some() {
        None
    } else {
        upstream_proxy_from_saved_policy_with_runtime_secret(
            store,
            settings,
            &endpoint.upstream_proxy,
            runtime_secrets.upstream_proxy.take(),
        )?
    };
    Some(SshConfig {
        host: endpoint.host.clone(),
        port: endpoint.port,
        username: endpoint.username.clone(),
        auth,
        timeout_secs: endpoint.connect_timeout_seconds,
        proxy_chain: (!proxy_chain.is_empty()).then_some(proxy_chain),
        upstream_proxy,
        proxy_command,
        identity_agent: endpoint.identity_agent.clone(),
        legacy_ssh_compatibility: endpoint.legacy_ssh_compatibility,
        ssh_algorithms: endpoint.ssh_algorithms.clone(),
        strict_host_key_checking: true,
        ..SshConfig::default()
    })
}

fn x11_forward_policy(options: ConnectionX11ForwardingOptions) -> Option<X11ForwardPolicy> {
    if !options.enabled {
        return None;
    }
    match options.mode {
        ConnectionX11ForwardingMode::Trusted => Some(X11ForwardPolicy::trusted()),
        ConnectionX11ForwardingMode::Untrusted if options.untrusted_timeout_seconds == 0 => {
            Some(X11ForwardPolicy::untrusted().without_timeout())
        }
        ConnectionX11ForwardingMode::Untrusted => Some(
            X11ForwardPolicy::untrusted()
                .with_timeout_millis(u64::from(options.untrusted_timeout_seconds) * 1_000),
        ),
    }
}

fn auth_method_from_saved_auth_with_runtime_secret(
    store: &ConnectionStore,
    auth: &SavedAuth,
    runtime_secret: Option<SecretString>,
) -> Option<AuthMethod> {
    match (auth, runtime_secret) {
        (
            SavedAuth::KerberosPreferred {
                server_identity,
                delegate_credentials,
                fallback,
            },
            runtime_secret,
        ) => Some(AuthMethod::kerberos_preferred(
            auth_method_from_saved_auth_with_runtime_secret(store, fallback, runtime_secret)?,
            server_identity.clone(),
            *delegate_credentials,
        )),
        (SavedAuth::Password { .. }, Some(password)) => {
            Some(AuthMethod::password_secret(password.into_zeroizing()))
        }
        (SavedAuth::Key { key_path, .. }, Some(passphrase)) => Some(AuthMethod::key_secret(
            key_path.clone(),
            Some(passphrase.into_zeroizing()),
        )),
        (
            SavedAuth::Certificate {
                key_path,
                cert_path,
                ..
            },
            Some(passphrase),
        ) => Some(AuthMethod::certificate_secret(
            key_path.clone(),
            cert_path.clone(),
            Some(passphrase.into_zeroizing()),
        )),
        (SavedAuth::ManagedKey { key_id, .. }, Some(passphrase)) => Some(
            AuthMethod::managed_key_secret(key_id.clone(), Some(passphrase.into_zeroizing())),
        ),
        (SavedAuth::Agent | SavedAuth::KeyboardInteractive | SavedAuth::Shared { .. }, Some(_)) => {
            None
        }
        (_, None) => auth_method_from_saved_auth(store, auth),
    }
}

fn upstream_proxy_from_saved_policy_with_runtime_secret(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    policy: &SavedUpstreamProxyPolicy,
    runtime_secret: Option<SecretString>,
) -> Option<Option<UpstreamProxyConfig>> {
    match (policy, runtime_secret) {
        (SavedUpstreamProxyPolicy::Custom { proxy }, Some(password)) => {
            let SavedUpstreamProxyAuth::Password { username, .. } = &proxy.auth else {
                return None;
            };
            Some(Some(UpstreamProxyConfig {
                protocol: match proxy.protocol {
                    oxideterm_connections::SavedUpstreamProxyProtocol::Socks5 => {
                        UpstreamProxyProtocol::Socks5
                    }
                    oxideterm_connections::SavedUpstreamProxyProtocol::HttpConnect => {
                        UpstreamProxyProtocol::HttpConnect
                    }
                },
                host: proxy.host.clone(),
                port: proxy.port,
                auth: UpstreamProxyAuth::Password {
                    username: username.clone(),
                    password: password.into_zeroizing(),
                },
                remote_dns: proxy.remote_dns,
                no_proxy: proxy.no_proxy.clone(),
            }))
        }
        (SavedUpstreamProxyPolicy::UseGlobal | SavedUpstreamProxyPolicy::Direct, Some(_)) => None,
        (_, None) => upstream_proxy_config_from_saved_policy(store, settings, policy).ok(),
    }
}

pub fn proxy_command_from_saved_connection(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    connection: &SavedConnection,
    runtime_command: Option<SecretString>,
) -> Option<ProxyCommandConfig> {
    if let Some(saved_command) = connection.proxy_command.as_ref() {
        if !settings.ssh_config.allow_proxy_command {
            return Some(ProxyCommandConfig::AuthorizationRequired);
        }
        let command = runtime_command.or_else(|| store.get_saved_proxy_command(saved_command).ok());
        return Some(command.map_or(ProxyCommandConfig::Unavailable, |command| {
            proxy_command_from_value(
                true,
                command,
                &connection.name,
                &connection.host,
                Some(&connection.username),
                Some(connection.port),
            )
        }));
    }
    if !connection.tags.iter().any(|tag| tag == SSH_CONFIG_TAG) {
        return None;
    }
    if !connection
        .tags
        .iter()
        .any(|tag| tag == SSH_PROXY_COMMAND_TAG)
    {
        return None;
    }
    let alias = connection
        .options
        .ssh_config_auth
        .as_ref()
        .map_or(connection.name.as_str(), |policy| policy.alias.as_str());
    imported_proxy_command(
        alias,
        &connection.host,
        connection.port,
        &connection.username,
        settings.ssh_config.allow_proxy_command,
    )
}

pub fn imported_proxy_command(
    alias: &str,
    hostname: &str,
    port: u16,
    user: &str,
    authorized: bool,
) -> Option<ProxyCommandConfig> {
    let Some(host) = resolve_ssh_config_alias(alias).ok().flatten() else {
        return Some(ProxyCommandConfig::Unavailable);
    };
    if host.proxy_command.is_none()
        || host.hostname.as_deref().unwrap_or(alias) != hostname
        || host.port.unwrap_or(22) != port
        || host.user.as_deref().is_some_and(|u| u != user)
    {
        return Some(ProxyCommandConfig::Unavailable);
    }
    proxy_command_runtime_policy(authorized, host.proxy_command)
}

pub(crate) fn proxy_command_runtime_policy(
    authorized: bool,
    words: Option<Vec<oxideterm_connections::SecretString>>,
) -> Option<ProxyCommandConfig> {
    let words = words?;
    if !authorized {
        return Some(ProxyCommandConfig::AuthorizationRequired);
    }
    // ProxyCommand remains runtime-only and zeroized; it is never copied into the
    // saved connection record or exposed through diagnostics.
    ProxyCommandConfig::direct(
        words
            .into_iter()
            .map(|word| word.into_zeroizing())
            .collect(),
    )
}

pub fn proxy_command_from_value(
    authorized: bool,
    command: SecretString,
    alias: &str,
    hostname: &str,
    user: Option<&str>,
    port: Option<u16>,
) -> ProxyCommandConfig {
    if !authorized {
        return ProxyCommandConfig::AuthorizationRequired;
    }
    proxy_command_runtime_policy(
        true,
        Some(resolve_proxy_command(command, alias, hostname, user, port)),
    )
    .unwrap_or(ProxyCommandConfig::Unavailable)
}

pub fn proxy_chain_config_from_saved_connection(
    store: &ConnectionStore,
    conn: &SavedConnection,
) -> Option<Vec<ProxyHopConfig>> {
    if conn.proxy_chain.is_empty() {
        return legacy_jump_host_proxy_chain(store, conn);
    }
    let policy = conn.ssh_import_policy();
    conn.proxy_chain
        .iter()
        .enumerate()
        .map(|(index, hop)| {
            let mut auth = auth_method_from_saved_auth(store, &hop.auth)?;
            if let Some(ids) = policy
                .as_ref()
                .and_then(|p| p.hop(index, &hop.host, hop.port, &hop.username))
            {
                auth.apply_identities(ids);
            }
            Some(ProxyHopConfig {
                totp: store.totp_binding(hop.totp_credential_id.as_deref()),
                host: hop.host.clone(),
                port: hop.port,
                username: hop.username.clone(),
                auth,
                agent_forwarding: hop.agent_forwarding,
                identity_agent: hop.identity_agent.clone(),
                agent_forwarding_socket: hop.agent_forwarding_socket.clone(),
                legacy_ssh_compatibility: hop.legacy_ssh_compatibility,
                ssh_algorithms: hop.ssh_algorithms.clone(),
                strict_host_key_checking: true,
                trust_host_key: None,
                expected_host_key_fingerprint: None,
            })
        })
        .collect()
}

fn legacy_jump_host_proxy_chain(
    store: &ConnectionStore,
    connection: &SavedConnection,
) -> Option<Vec<ProxyHopConfig>> {
    let Some(jump_id) = connection.options.jump_host.as_deref() else {
        return Some(Vec::new());
    };
    if jump_id == connection.id {
        return None;
    }
    let jump = store.get(jump_id)?;
    let mut auth = auth_method_from_saved_auth(store, &jump.auth)?;
    if let Some(policy) = jump.ssh_import_policy() {
        auth.apply_identities(&policy.target);
    }
    Some(vec![ProxyHopConfig {
        totp: store.totp_binding(jump.options.totp_credential_id.as_deref()),
        host: jump.host.clone(),
        port: jump.port,
        username: jump.username.clone(),
        auth,
        agent_forwarding: jump.options.agent_forwarding,
        identity_agent: jump.options.identity_agent.clone(),
        agent_forwarding_socket: jump.options.agent_forwarding_socket.clone(),
        legacy_ssh_compatibility: jump.options.legacy_ssh_compatibility,
        ssh_algorithms: jump.options.ssh_algorithms.clone(),
        strict_host_key_checking: true,
        trust_host_key: None,
        expected_host_key_fingerprint: None,
    }])
}

pub fn ssh_config_for_saved_connection_hop(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    connection: &SavedConnection,
    hop_index: u32,
) -> Option<SshConfig> {
    resolve_saved_connection_hop(store, settings, connection, hop_index).map(|(config, _)| config)
}

/// Returns the materialized hop and whether it is the destination of the resolved route.
pub fn resolve_saved_connection_hop(
    store: &ConnectionStore,
    settings: &PersistedSettings,
    connection: &SavedConnection,
    hop_index: u32,
) -> Option<(SshConfig, bool)> {
    let hop_index = hop_index as usize;
    let mut target = ssh_config_from_saved_connection(store, settings, connection)?;
    let hops = target.proxy_chain.take().unwrap_or_default();
    if hop_index == hops.len() {
        return Some((target, true));
    }
    if let Some(hop) = hops.into_iter().nth(hop_index) {
        return Some((
            SshConfig {
                totp: hop.totp,
                host: hop.host,
                port: hop.port,
                username: hop.username,
                auth: hop.auth,
                timeout_secs: connection.options.effective_connect_timeout_seconds(),
                keep_alive_interval_secs: connection
                    .options
                    .effective_keep_alive_interval_seconds(),
                keep_alive_count_max: connection.options.effective_keep_alive_count_max(),
                proxy_chain: None,
                upstream_proxy: target.upstream_proxy.clone(),
                agent_forwarding: hop.agent_forwarding,
                identity_agent: hop.identity_agent,
                agent_forwarding_socket: hop.agent_forwarding_socket,
                legacy_ssh_compatibility: hop.legacy_ssh_compatibility,
                ssh_algorithms: hop.ssh_algorithms,
                strict_host_key_checking: hop.strict_host_key_checking,
                trust_host_key: hop.trust_host_key,
                expected_host_key_fingerprint: hop.expected_host_key_fingerprint,
                disable_remote_env_detection: target.disable_remote_env_detection,
                ..SshConfig::default()
            },
            false,
        ));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_x11_options_become_non_secret_runtime_policy() {
        let policy = x11_forward_policy(ConnectionX11ForwardingOptions {
            enabled: true,
            mode: ConnectionX11ForwardingMode::Untrusted,
            untrusted_timeout_seconds: 900,
        })
        .unwrap();

        assert_eq!(policy.timeout_millis, Some(900_000));
        assert!(!policy.is_trusted());
        assert_eq!(
            x11_forward_policy(ConnectionX11ForwardingOptions {
                enabled: true,
                mode: ConnectionX11ForwardingMode::Untrusted,
                untrusted_timeout_seconds: 0,
            })
            .unwrap()
            .timeout_millis,
            None
        );
        assert!(x11_forward_policy(ConnectionX11ForwardingOptions::default()).is_none());
    }
}
