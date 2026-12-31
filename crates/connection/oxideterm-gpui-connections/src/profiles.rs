// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

#[cfg(test)]
use oxideterm_connections::SavedMoshProfileRuntimeSecrets;
use oxideterm_connections::{
    ConnectionStore, SaveConnectionWithSftpPolicy, SavedAuth, SavedConnection, SavedProxyCommand,
    SavedProxyHop, SavedUpstreamProxyAuth, SavedUpstreamProxyConfig, SavedUpstreamProxyPolicy,
    SecretString, StandaloneSftpEndpoint,
};
use oxideterm_connections::{SavedEtJumphost, SavedEtProfile, SavedEtProfileRuntimeSecrets};
use oxideterm_ssh::{AuthMethod, ProxyHopConfig, SshConfig};
use zeroize::Zeroize;

use crate::{
    conversion::take_zeroizing_secret,
    form_state::{
        NewConnectionForm, NewConnectionProxyHop, NewConnectionUpstreamProxyAuth,
        NewConnectionUpstreamProxyPolicy, SshAuthTab, StandaloneSftpSecondaryForm,
        identity_agent_from_form, ssh_auth_tab_from_saved_auth,
    },
    launch::{EtConnectionOptions, EtJumphostConnectionOptions, MoshConnectionOptions},
};

fn saved_authentication_plan(
    fallback: SavedAuth,
    enabled: bool,
    server_identity: &str,
    delegate_credentials: bool,
) -> SavedAuth {
    if !enabled {
        return fallback;
    }
    SavedAuth::with_kerberos_preferred(
        fallback,
        (!server_identity.trim().is_empty()).then(|| server_identity.trim().to_string()),
        delegate_credentials,
    )
}

fn runtime_authentication_plan(
    fallback: AuthMethod,
    enabled: bool,
    server_identity: &str,
    delegate_credentials: bool,
) -> AuthMethod {
    if !enabled {
        return fallback;
    }
    AuthMethod::kerberos_preferred(
        fallback,
        (!server_identity.trim().is_empty()).then(|| server_identity.trim().to_string()),
        delegate_credentials,
    )
}

pub use crate::form_state::parse_mosh_udp_port;

pub fn mosh_password_draft_is_persistent(form: &NewConnectionForm) -> bool {
    form.save_password || (form.mosh_profile_id.is_some() && !form.password.is_empty())
}

pub fn et_password_draft_is_persistent(form: &NewConnectionForm) -> bool {
    form.save_password || (form.et_profile_id.is_some() && !form.password.is_empty())
}

pub fn rdp_proxy_policy_from_form(
    form: &mut NewConnectionForm,
) -> Result<SavedUpstreamProxyPolicy, &'static str> {
    Ok(match form.upstream_proxy_policy {
        NewConnectionUpstreamProxyPolicy::UseGlobal => SavedUpstreamProxyPolicy::UseGlobal,
        NewConnectionUpstreamProxyPolicy::Direct => SavedUpstreamProxyPolicy::Direct,
        NewConnectionUpstreamProxyPolicy::Custom => {
            let host = form.upstream_proxy_host.trim().to_string();
            if host.is_empty() {
                return Err("modals.new_connection.remote_desktop_proxy_host_required");
            }
            let port = form
                .upstream_proxy_port
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|port| *port > 0)
                .ok_or("modals.new_connection.remote_desktop_proxy_port_invalid")?;
            let auth = match form.upstream_proxy_auth {
                NewConnectionUpstreamProxyAuth::None => SavedUpstreamProxyAuth::None,
                NewConnectionUpstreamProxyAuth::Password => {
                    let username = form.upstream_proxy_username.trim().to_string();
                    if username.is_empty() {
                        return Err("modals.new_connection.remote_desktop_proxy_username_required");
                    }
                    SavedUpstreamProxyAuth::Password {
                        username,
                        keychain_id: form.upstream_proxy_password_keychain_id.clone(),
                        plaintext_password: (!form.upstream_proxy_password.is_empty()).then(|| {
                            SecretString::from(std::mem::take(&mut form.upstream_proxy_password))
                        }),
                    }
                }
            };
            SavedUpstreamProxyPolicy::Custom {
                proxy: SavedUpstreamProxyConfig {
                    protocol: oxideterm_connections::SavedUpstreamProxyProtocol::Socks5,
                    host,
                    port,
                    auth,
                    remote_dns: form.upstream_proxy_remote_dns,
                    no_proxy: form.upstream_proxy_no_proxy.trim().to_string(),
                },
            }
        }
    })
}

pub fn saved_profile_notes(notes: &str) -> Option<String> {
    let notes = notes.trim();
    (!notes.is_empty()).then(|| notes.to_string())
}

fn standalone_sftp_secondary_target_matches(
    form: &StandaloneSftpSecondaryForm,
    endpoint: &StandaloneSftpEndpoint,
) -> bool {
    form.host.trim() == endpoint.host
        && form.port.trim().parse::<u16>().ok() == Some(endpoint.port)
        && form.username.trim() == endpoint.username
}

fn standalone_sftp_secondary_auth_matches(
    form: &StandaloneSftpSecondaryForm,
    auth: &SavedAuth,
) -> bool {
    form.shared_credential_id.as_deref() == auth.shared_credential_id()
        && form.auth_tab == ssh_auth_tab_from_saved_auth(auth)
        && form.gssapi_enabled == auth.gssapi_options().is_some()
        && form.key_path.trim() == auth.key_path().unwrap_or_default()
        && form.cert_path.trim() == auth.cert_path().unwrap_or_default()
        && form.managed_key_id.trim() == auth.managed_key_id().unwrap_or_default()
        && form.gssapi_server_identity.trim()
            == auth
                .gssapi_options()
                .and_then(|(identity, _)| identity)
                .unwrap_or_default()
        && form.gssapi_delegate_credentials
            == auth.gssapi_options().is_some_and(|(_, delegate)| delegate)
}

pub fn saved_standalone_sftp_proxy_hop_from_form(
    hop: &mut NewConnectionProxyHop,
) -> anyhow::Result<SavedProxyHop> {
    let host = hop.host.trim().to_string();
    let username = hop.username.trim().to_string();
    if host.is_empty() || username.is_empty() {
        anyhow::bail!("Proxy host and username are required");
    }
    let port = hop
        .port
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
        .ok_or_else(|| anyhow::anyhow!("Proxy port is invalid"))?;
    let fallback = if let Some(credential_id) = &hop.shared_credential_id {
        SavedAuth::Shared {
            credential_id: credential_id.clone(),
        }
    } else {
        match hop.auth_tab {
            SshAuthTab::Password => SavedAuth::Password {
                empty_password: hop.empty_password,
                keychain_id: None,
                plaintext_password: (!hop.empty_password && !hop.password.is_empty())
                    .then(|| SecretString::from(std::mem::take(&mut hop.password))),
            },
            SshAuthTab::Agent => SavedAuth::Agent,
            SshAuthTab::DefaultKey => SavedAuth::Key {
                key_path: String::new(),
                has_passphrase: !hop.passphrase.is_empty(),
                passphrase_keychain_id: None,
                plaintext_passphrase: (!hop.passphrase.is_empty())
                    .then(|| SecretString::from(std::mem::take(&mut hop.passphrase))),
            },
            SshAuthTab::SshKey => SavedAuth::Key {
                key_path: hop.key_path.trim().to_string(),
                has_passphrase: !hop.passphrase.is_empty(),
                passphrase_keychain_id: None,
                plaintext_passphrase: (!hop.passphrase.is_empty())
                    .then(|| SecretString::from(std::mem::take(&mut hop.passphrase))),
            },
            SshAuthTab::ManagedKey => SavedAuth::ManagedKey {
                key_id: hop.managed_key_id.trim().to_string(),
                passphrase_keychain_id: None,
                plaintext_passphrase: (!hop.passphrase.is_empty())
                    .then(|| SecretString::from(std::mem::take(&mut hop.passphrase))),
            },
            SshAuthTab::Certificate => SavedAuth::Certificate {
                key_path: hop.key_path.trim().to_string(),
                cert_path: hop.cert_path.trim().to_string(),
                has_passphrase: !hop.passphrase.is_empty(),
                passphrase_keychain_id: None,
                plaintext_passphrase: (!hop.passphrase.is_empty())
                    .then(|| SecretString::from(std::mem::take(&mut hop.passphrase))),
            },
            SshAuthTab::TwoFactor => SavedAuth::KeyboardInteractive,
        }
    };
    let auth = saved_authentication_plan(
        fallback,
        hop.gssapi_enabled,
        &hop.gssapi_server_identity,
        hop.gssapi_delegate_credentials,
    );
    Ok(SavedProxyHop {
        saved_connection_id: hop.source_connection_id(),
        totp_credential_id: hop.totp_credential_id.clone(),
        host,
        port,
        username,
        auth,
        agent_forwarding: hop.agent_forwarding,
        identity_agent: identity_agent_from_form(&hop.identity_agent),
        agent_forwarding_socket: hop.agent_forwarding_socket.clone(),
        legacy_ssh_compatibility: hop.legacy_ssh_compatibility,
        ssh_algorithms: hop.ssh_algorithms.clone(),
    })
}

fn saved_standalone_sftp_secondary_route_from_form(
    connection_store: &ConnectionStore,
    form: &mut StandaloneSftpSecondaryForm,
    existing: Option<&StandaloneSftpEndpoint>,
    missing_credentials_message: &str,
) -> anyhow::Result<(
    Vec<SavedProxyHop>,
    SavedUpstreamProxyPolicy,
    Option<SavedProxyCommand>,
)> {
    let saved_auth_copies = saved_proxy_hop_auth_copies(
        connection_store,
        &form.proxy_hops,
        missing_credentials_message,
    )?;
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
        existing.map_or(&[], |endpoint| endpoint.proxy_chain.as_slice()),
        edit_sources,
        saved_auth_copies,
        missing_credentials_message,
    )?;

    let upstream_proxy = match form.upstream_proxy_policy {
        NewConnectionUpstreamProxyPolicy::UseGlobal => SavedUpstreamProxyPolicy::UseGlobal,
        NewConnectionUpstreamProxyPolicy::Direct => SavedUpstreamProxyPolicy::Direct,
        NewConnectionUpstreamProxyPolicy::Custom => {
            let host = form.upstream_proxy_host.trim().to_string();
            if host.is_empty() {
                anyhow::bail!("Upstream proxy host is required");
            }
            let port = form
                .upstream_proxy_port
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|port| *port > 0)
                .ok_or_else(|| anyhow::anyhow!("Upstream proxy port is invalid"))?;
            let auth = match form.upstream_proxy_auth {
                NewConnectionUpstreamProxyAuth::None => SavedUpstreamProxyAuth::None,
                NewConnectionUpstreamProxyAuth::Password => {
                    let username = form.upstream_proxy_username.trim().to_string();
                    if username.is_empty() {
                        anyhow::bail!("Upstream proxy username is required");
                    }
                    SavedUpstreamProxyAuth::Password {
                        username,
                        keychain_id: form.upstream_proxy_password_keychain_id.clone(),
                        plaintext_password: (!form.upstream_proxy_password.is_empty()).then(|| {
                            SecretString::from(std::mem::take(&mut form.upstream_proxy_password))
                        }),
                    }
                }
            };
            SavedUpstreamProxyPolicy::Custom {
                proxy: SavedUpstreamProxyConfig {
                    protocol: form.upstream_proxy_protocol,
                    host,
                    port,
                    auth,
                    remote_dns: form.upstream_proxy_remote_dns,
                    no_proxy: form.upstream_proxy_no_proxy.trim().to_string(),
                },
            }
        }
    };
    let proxy_command = if form.proxy_command_enabled {
        if form.proxy_command.trim().is_empty() && form.proxy_command_keychain_id.is_none() {
            anyhow::bail!("ProxyCommand value is required");
        }
        Some(SavedProxyCommand {
            keychain_id: form.proxy_command_keychain_id.clone(),
            plaintext_command: (!form.proxy_command.trim().is_empty())
                .then(|| SecretString::from(std::mem::take(&mut form.proxy_command))),
        })
    } else {
        None
    };
    Ok((proxy_chain, upstream_proxy, proxy_command))
}

pub fn saved_standalone_sftp_secondary_endpoint_from_form(
    connection_store: &ConnectionStore,
    form: &mut StandaloneSftpSecondaryForm,
    existing: Option<&StandaloneSftpEndpoint>,
    missing_credentials_message: &str,
) -> anyhow::Result<StandaloneSftpEndpoint> {
    let host = form.host.trim().to_string();
    let username = form.username.trim().to_string();
    if host.is_empty() {
        anyhow::bail!("Second SFTP host is required");
    }
    if username.is_empty() {
        anyhow::bail!("Second SFTP username is required");
    }
    let port = form
        .port
        .trim()
        .parse::<u16>()
        .ok()
        .filter(|port| *port > 0)
        .ok_or_else(|| anyhow::anyhow!("Second SFTP port is invalid"))?;
    let can_preserve_auth = existing.is_some_and(|endpoint| {
        form.empty_password == endpoint.auth.uses_empty_password()
            && (form.save_password
                || !matches!(
                    endpoint.auth.conventional_fallback(),
                    SavedAuth::Password {
                        keychain_id: Some(_),
                        ..
                    }
                ))
            && standalone_sftp_secondary_target_matches(form, endpoint)
            && standalone_sftp_secondary_auth_matches(form, &endpoint.auth)
            && form.password.is_empty()
            && form.passphrase.is_empty()
    });
    let auth = if can_preserve_auth {
        existing.expect("checked above").auth.clone()
    } else {
        let fallback = if let Some(credential_id) = &form.shared_credential_id {
            SavedAuth::Shared {
                credential_id: credential_id.clone(),
            }
        } else {
            match form.auth_tab {
                SshAuthTab::Password => SavedAuth::Password {
                    empty_password: form.empty_password,

                    keychain_id: None,
                    plaintext_password: (form.save_password && !form.password.is_empty())
                        .then(|| SecretString::from(std::mem::take(&mut form.password))),
                },
                SshAuthTab::Agent => SavedAuth::Agent,
                SshAuthTab::DefaultKey => SavedAuth::Key {
                    key_path: String::new(),
                    has_passphrase: !form.passphrase.is_empty(),
                    passphrase_keychain_id: None,
                    plaintext_passphrase: (!form.passphrase.is_empty())
                        .then(|| SecretString::from(std::mem::take(&mut form.passphrase))),
                },
                SshAuthTab::SshKey => SavedAuth::Key {
                    key_path: form.key_path.trim().to_string(),
                    has_passphrase: !form.passphrase.is_empty(),
                    passphrase_keychain_id: None,
                    plaintext_passphrase: (!form.passphrase.is_empty())
                        .then(|| SecretString::from(std::mem::take(&mut form.passphrase))),
                },
                SshAuthTab::ManagedKey => SavedAuth::ManagedKey {
                    key_id: form.managed_key_id.trim().to_string(),
                    passphrase_keychain_id: None,
                    plaintext_passphrase: (!form.passphrase.is_empty())
                        .then(|| SecretString::from(std::mem::take(&mut form.passphrase))),
                },
                SshAuthTab::Certificate => SavedAuth::Certificate {
                    key_path: form.key_path.trim().to_string(),
                    cert_path: form.cert_path.trim().to_string(),
                    has_passphrase: !form.passphrase.is_empty(),
                    passphrase_keychain_id: None,
                    plaintext_passphrase: (!form.passphrase.is_empty())
                        .then(|| SecretString::from(std::mem::take(&mut form.passphrase))),
                },
                SshAuthTab::TwoFactor => SavedAuth::KeyboardInteractive,
            }
        };
        saved_authentication_plan(
            fallback,
            form.gssapi_enabled,
            &form.gssapi_server_identity,
            form.gssapi_delegate_credentials,
        )
    };
    let (proxy_chain, upstream_proxy, proxy_command) =
        saved_standalone_sftp_secondary_route_from_form(
            connection_store,
            form,
            existing,
            missing_credentials_message,
        )?;
    let mut endpoint = StandaloneSftpEndpoint::new(host, port, username, auth);
    endpoint.proxy_chain = proxy_chain;
    endpoint.upstream_proxy = upstream_proxy;
    endpoint.proxy_command = proxy_command;
    endpoint.connect_timeout_seconds = form.connect_timeout_seconds;
    endpoint.identity_agent = identity_agent_from_form(&form.identity_agent);
    endpoint.legacy_ssh_compatibility = form.legacy_ssh_compatibility;
    endpoint.ssh_algorithms = form.ssh_algorithms.clone();
    endpoint.initial_remote_path = (!form.initial_remote_path.trim().is_empty())
        .then(|| form.initial_remote_path.trim().to_string());
    endpoint.validate()?;
    Ok(endpoint)
}

pub fn saved_mosh_auth_from_form(form: &mut NewConnectionForm) -> SavedAuth {
    if let Some(credential_id) = &form.shared_credential_id {
        return saved_authentication_plan(
            SavedAuth::Shared {
                credential_id: credential_id.clone(),
            },
            form.gssapi_enabled,
            &form.gssapi_server_identity,
            form.gssapi_delegate_credentials,
        );
    }
    let persist_password = mosh_password_draft_is_persistent(form);
    saved_terminal_bootstrap_auth_from_form(form, persist_password)
}

pub fn saved_et_auth_from_form(form: &mut NewConnectionForm) -> SavedAuth {
    let persist_password = et_password_draft_is_persistent(form);
    saved_terminal_bootstrap_auth_from_form(form, persist_password)
}

fn saved_terminal_bootstrap_auth_from_form(
    form: &mut NewConnectionForm,
    persist_password: bool,
) -> SavedAuth {
    let fallback = match form.auth_tab {
        SshAuthTab::Password => {
            // Editing follows SSH property semantics: a newly entered password is
            // an explicit replacement and crosses directly into protected storage.
            let plaintext_password = (persist_password && !form.password.is_empty())
                .then(|| SecretString::from(std::mem::take(&mut form.password)));
            SavedAuth::Password {
                empty_password: form.empty_password,

                // An unchanged edit keeps the protected value by reference; a replacement
                // reuses that same owner while new profiles honor the save-password choice.
                keychain_id: persist_password
                    .then(|| form.saved_password_keychain_id.clone())
                    .flatten(),
                plaintext_password,
            }
        }
        SshAuthTab::Agent => SavedAuth::Agent,
        SshAuthTab::DefaultKey => SavedAuth::Key {
            key_path: String::new(),
            has_passphrase: !form.passphrase.is_empty(),
            passphrase_keychain_id: None,
            plaintext_passphrase: (!form.passphrase.is_empty())
                .then(|| SecretString::from(std::mem::take(&mut form.passphrase))),
        },
        SshAuthTab::SshKey => SavedAuth::Key {
            key_path: form.key_path.trim().to_string(),
            has_passphrase: !form.passphrase.is_empty(),
            passphrase_keychain_id: None,
            plaintext_passphrase: (!form.passphrase.is_empty())
                .then(|| SecretString::from(std::mem::take(&mut form.passphrase))),
        },
        SshAuthTab::ManagedKey => SavedAuth::ManagedKey {
            key_id: form.managed_key_id.trim().to_string(),
            passphrase_keychain_id: None,
            plaintext_passphrase: (!form.passphrase.is_empty())
                .then(|| SecretString::from(std::mem::take(&mut form.passphrase))),
        },
        SshAuthTab::Certificate => SavedAuth::Certificate {
            key_path: form.key_path.trim().to_string(),
            cert_path: form.cert_path.trim().to_string(),
            has_passphrase: !form.passphrase.is_empty(),
            passphrase_keychain_id: None,
            plaintext_passphrase: (!form.passphrase.is_empty())
                .then(|| SecretString::from(std::mem::take(&mut form.passphrase))),
        },
        SshAuthTab::TwoFactor => SavedAuth::KeyboardInteractive,
    };
    saved_authentication_plan(
        fallback,
        form.gssapi_enabled,
        &form.gssapi_server_identity,
        form.gssapi_delegate_credentials,
    )
}

pub fn runtime_mosh_auth_from_form(
    form: &mut NewConnectionForm,
    store: &ConnectionStore,
) -> Option<AuthMethod> {
    if let Some(credential_id) = &form.shared_credential_id {
        let auth = oxideterm_session_adapter::auth_method_from_saved_auth(
            store,
            &SavedAuth::Shared {
                credential_id: credential_id.clone(),
            },
        )?;
        return Some(runtime_authentication_plan(
            auth,
            form.gssapi_enabled,
            &form.gssapi_server_identity,
            form.gssapi_delegate_credentials,
        ));
    }
    Some(runtime_terminal_bootstrap_auth_from_form(form, None))
}

pub fn runtime_et_auth_from_form(form: &mut NewConnectionForm) -> AuthMethod {
    runtime_et_auth_with_saved_secret(form, None)
}

pub(crate) fn runtime_et_auth_with_saved_secret(
    form: &mut NewConnectionForm,
    secret: Option<SecretString>,
) -> AuthMethod {
    runtime_terminal_bootstrap_auth_from_form(form, secret.map(SecretString::into_zeroizing))
}

fn runtime_terminal_bootstrap_auth_from_form(
    form: &mut NewConnectionForm,
    saved_secret: Option<zeroize::Zeroizing<String>>,
) -> AuthMethod {
    let passphrase = |draft: &mut String, saved_secret| {
        if draft.is_empty() {
            saved_secret
        } else {
            Some(take_zeroizing_secret(draft))
        }
    };
    let fallback = match form.auth_tab {
        SshAuthTab::Password => {
            if form.empty_password {
                form.password.zeroize();
                AuthMethod::password("")
            } else if form.password.is_empty() {
                saved_secret.map_or_else(AuthMethod::password_prompt, AuthMethod::password_secret)
            } else {
                AuthMethod::password_secret(take_zeroizing_secret(&mut form.password))
            }
        }
        SshAuthTab::Agent => AuthMethod::Agent,
        SshAuthTab::DefaultKey => {
            AuthMethod::key_secret("", passphrase(&mut form.passphrase, saved_secret))
        }
        SshAuthTab::SshKey => AuthMethod::key_secret(
            form.key_path.trim().to_string(),
            passphrase(&mut form.passphrase, saved_secret),
        ),
        SshAuthTab::ManagedKey => AuthMethod::managed_key_secret(
            form.managed_key_id.trim().to_string(),
            passphrase(&mut form.passphrase, saved_secret),
        ),
        SshAuthTab::Certificate => AuthMethod::certificate_secret(
            form.key_path.trim().to_string(),
            form.cert_path.trim().to_string(),
            passphrase(&mut form.passphrase, saved_secret),
        ),
        SshAuthTab::TwoFactor => AuthMethod::KeyboardInteractive,
    };
    runtime_authentication_plan(
        fallback,
        form.gssapi_enabled,
        &form.gssapi_server_identity,
        form.gssapi_delegate_credentials,
    )
}

pub use oxideterm_session_adapter::runtime_mosh_config_from_saved;

fn runtime_terminal_proxy_chain(
    store: &ConnectionStore,
    proxy_chain: &[SavedProxyHop],
    secrets: Vec<Option<SecretString>>,
    resolve_auth: impl Fn(&SavedAuth, Option<SecretString>) -> Option<AuthMethod>,
) -> Option<Vec<ProxyHopConfig>> {
    if proxy_chain.len() != secrets.len() {
        return None;
    }
    proxy_chain
        .iter()
        .zip(secrets)
        .map(|(hop, secret)| {
            Some(ProxyHopConfig {
                totp: store.totp_binding(hop.totp_credential_id.as_deref()),
                host: hop.host.clone(),
                port: hop.port,
                username: hop.username.clone(),
                auth: resolve_auth(&hop.auth, secret)?,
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

pub(crate) fn runtime_et_saved_auth(
    store: &ConnectionStore,
    auth: &SavedAuth,
    secret: Option<SecretString>,
) -> Option<AuthMethod> {
    if auth.shared_credential_id().is_some() {
        return None;
    }
    let secret = match (secret, auth.conventional_fallback()) {
        (None, SavedAuth::Password { .. }) => Some(store.get_saved_auth_password(auth).ok()?),
        (None, _) => store.get_saved_auth_passphrase(auth).ok()?,
        (secret, _) => secret,
    };
    oxideterm_session_adapter::auth_method_from_bootstrap_secret(store, auth, secret)
}

pub fn runtime_et_config_from_saved(
    store: &ConnectionStore,
    profile: &SavedEtProfile,
    secrets: SavedEtProfileRuntimeSecrets,
    auth_override: Option<AuthMethod>,
) -> Option<(SshConfig, Option<EtJumphostConnectionOptions>)> {
    let auth =
        auth_override.or_else(|| runtime_et_saved_auth(store, &profile.auth, secrets.auth))?;
    let proxy_chain = runtime_terminal_proxy_chain(
        store,
        &profile.proxy_chain,
        secrets.proxy_chain,
        |auth, secret| runtime_et_saved_auth(store, auth, secret),
    )?;
    let jumphost = if let Some(jump) = &profile.jumphost {
        Some(et_jumphost_options(
            jump,
            runtime_et_saved_auth(store, &jump.auth, secrets.jumphost_auth)?,
        ))
    } else {
        None
    };
    Some((
        SshConfig {
            host: profile.host.clone(),
            port: profile.ssh_port,
            username: profile.username.clone(),
            auth,
            proxy_chain: (!proxy_chain.is_empty()).then_some(proxy_chain),
            identity_agent: profile.identity_agent.clone(),
            legacy_ssh_compatibility: profile.legacy_ssh_compatibility,
            ssh_algorithms: profile.ssh_algorithms.clone(),
            strict_host_key_checking: true,
            pre_connect_command: profile.pre_connect_command.clone(),
            ..SshConfig::default()
        },
        jumphost,
    ))
}

pub(crate) fn et_jumphost_options(
    jump: &SavedEtJumphost,
    auth: AuthMethod,
) -> EtJumphostConnectionOptions {
    EtJumphostConnectionOptions::new(
        jump.et_port,
        SshConfig {
            host: jump.host.clone(),
            port: jump.ssh_port,
            username: jump.username.clone(),
            auth,
            strict_host_key_checking: true,
            ..SshConfig::default()
        },
        jump.server_executable.clone(),
        jump.server_fifo.clone(),
    )
}

/// Convert profile settings before attaching the credential-bearing jumphost from runtime config.
pub fn et_options_from_profile(profile: &SavedEtProfile) -> anyhow::Result<EtConnectionOptions> {
    fn rules(
        tunnels: &[oxideterm_connections::SavedEtTunnel],
        reverse: bool,
    ) -> anyhow::Result<Vec<oxideterm_et::EtTunnelSpec>> {
        tunnels
            .iter()
            .map(|rule| {
                let spec = crate::form_state::runtime_et_tunnel(rule);
                spec.validate(reverse)?;
                Ok(spec)
            })
            .collect()
    }
    Ok(EtConnectionOptions {
        origin: crate::form_state::TerminalLaunchOrigin::Manual,
        saved_profile_id: Some(profile.id.clone()),
        et_port: profile.et_port,
        et_host_override: profile.et_host_override.clone(),
        server_executable: profile.server_executable.clone(),
        server_fifo: profile.server_fifo.clone(),
        ip_family: profile.ip_family,
        disconnect_timeout_secs: profile.disconnect_timeout_secs,
        jumphost: None,
        tunnels: rules(&profile.tunnels, false)?,
        reverse_tunnels: rules(&profile.reverse_tunnels, true)?,
        post_connect_command: profile.post_connect_command.clone(),
        default_project_directory: profile.default_project_directory.clone(),
        terminal: profile.terminal.clone(),
        public_mcp_open_token: None,
        runtime_connection_attempt_id: None,
    })
}

pub fn mosh_options_from_profile(
    profile: &oxideterm_connections::MoshProfile,
) -> MoshConnectionOptions {
    MoshConnectionOptions {
        origin: crate::form_state::TerminalLaunchOrigin::Manual,
        saved_profile_id: Some(profile.id.clone()),
        server_executable: profile.server_executable.clone(),
        default_project_directory: profile.default_project_directory.clone(),
        udp_host_override: profile.udp_host_override.clone(),
        udp_port: profile.udp_port,
        ip_family: profile.ip_family,
        prediction: profile.prediction,
        locale: profile.locale.clone(),
        terminal: profile.terminal.clone(),
        public_mcp_open_token: None,
        runtime_connection_attempt_id: None,
    }
}

pub fn saved_proxy_hop_auth_copies(
    connection_store: &ConnectionStore,
    proxy_hops: &[NewConnectionProxyHop],
    missing_credentials_message: &str,
) -> anyhow::Result<Vec<Option<SavedAuth>>> {
    proxy_hops
        .iter()
        .map(|hop| {
            let Some(source) = hop.selected_auth_source() else {
                return Ok(None);
            };
            if hop.has_explicit_secret_draft() {
                return Ok(None);
            }
            let saved_connection = connection_store
                .get(source)
                .ok_or_else(|| anyhow::anyhow!(missing_credentials_message.to_string()))?;
            if !hop.matches_saved_connection(saved_connection) {
                return Err(anyhow::anyhow!(missing_credentials_message.to_string()));
            }
            connection_store
                .copy_saved_auth_for_new_owner(&saved_connection.auth)
                .map(Some)
        })
        .collect()
}

pub fn apply_saved_proxy_hop_auth_copies(
    request: &mut SaveConnectionWithSftpPolicy,
    runtime_proxy_hop_count: usize,
    auth_copies: Vec<Option<SavedAuth>>,
) {
    // Runtime ancestors already own their secrets; only form-added hops can reference a
    // saved connection whose credential must be copied into a new keychain owner.
    for (proxy_hop, auth_copy) in request
        .proxy_chain
        .iter_mut()
        .skip(runtime_proxy_hop_count)
        .zip(auth_copies)
    {
        if let Some(auth) = auth_copy {
            proxy_hop.auth = auth;
        }
    }
}

#[derive(Clone, Copy)]
pub struct EditedProxyHopSource {
    pub persisted_proxy_hop_index: Option<usize>,
    pub has_explicit_secret_draft: bool,
}

pub fn preserve_edited_proxy_hop_auth(
    proxy_chain: &mut [SavedProxyHop],
    persisted_proxy_chain: &[SavedProxyHop],
    edit_sources: Vec<EditedProxyHopSource>,
    saved_auth_copies: Vec<Option<SavedAuth>>,
    missing_credentials_message: &str,
) -> anyhow::Result<()> {
    if proxy_chain.len() != edit_sources.len() || proxy_chain.len() != saved_auth_copies.len() {
        anyhow::bail!(missing_credentials_message.to_string());
    }

    for ((request_hop, edit_source), saved_auth_copy) in proxy_chain
        .iter_mut()
        .zip(edit_sources)
        .zip(saved_auth_copies)
    {
        if let Some(saved_auth_copy) = saved_auth_copy {
            request_hop.auth = saved_auth_copy;
            continue;
        }
        if edit_source.has_explicit_secret_draft {
            continue;
        }
        let Some(persisted_proxy_hop_index) = edit_source.persisted_proxy_hop_index else {
            continue;
        };
        let persisted_hop = persisted_proxy_chain
            .get(persisted_proxy_hop_index)
            .ok_or_else(|| anyhow::anyhow!(missing_credentials_message.to_string()))?;
        if !proxy_hop_auth_target_matches(request_hop, persisted_hop) {
            anyhow::bail!(missing_credentials_message.to_string());
        }
        // The unchanged edit row keeps its existing keychain reference; no secret is loaded
        // into the form or copied into another owner during an in-place connection update.
        request_hop.auth = persisted_hop.auth.clone();
    }
    Ok(())
}

pub fn auth_for_duplicate_owner(
    connection_store: &ConnectionStore,
    auth: SavedAuth,
) -> anyhow::Result<SavedAuth> {
    match auth {
        SavedAuth::Password {
            keychain_id: _,
            plaintext_password: Some(password),
            ..
        } => Ok(SavedAuth::Password {
            empty_password: false,

            keychain_id: None,
            plaintext_password: Some(password),
        }),
        SavedAuth::Password {
            keychain_id: Some(_),
            plaintext_password: None,
            ..
        } => connection_store.copy_saved_auth_for_new_owner(&auth),
        SavedAuth::Key {
            key_path,
            has_passphrase,
            plaintext_passphrase: Some(passphrase),
            ..
        } => Ok(SavedAuth::Key {
            key_path,
            has_passphrase,
            passphrase_keychain_id: None,
            plaintext_passphrase: Some(passphrase),
        }),
        SavedAuth::Certificate {
            key_path,
            cert_path,
            has_passphrase,
            plaintext_passphrase: Some(passphrase),
            ..
        } => Ok(SavedAuth::Certificate {
            key_path,
            cert_path,
            has_passphrase,
            passphrase_keychain_id: None,
            plaintext_passphrase: Some(passphrase),
        }),
        SavedAuth::ManagedKey {
            key_id,
            plaintext_passphrase: Some(passphrase),
            ..
        } => Ok(SavedAuth::ManagedKey {
            key_id,
            passphrase_keychain_id: None,
            plaintext_passphrase: Some(passphrase),
        }),
        SavedAuth::Key {
            passphrase_keychain_id: Some(_),
            ..
        }
        | SavedAuth::Certificate {
            passphrase_keychain_id: Some(_),
            ..
        }
        | SavedAuth::ManagedKey {
            passphrase_keychain_id: Some(_),
            ..
        } => connection_store.copy_saved_auth_for_new_owner(&auth),
        auth => Ok(auth),
    }
}

pub fn upstream_proxy_for_duplicate_owner(
    connection_store: &ConnectionStore,
    policy: SavedUpstreamProxyPolicy,
) -> anyhow::Result<SavedUpstreamProxyPolicy> {
    let SavedUpstreamProxyPolicy::Custom { mut proxy } = policy else {
        return Ok(policy);
    };
    if let SavedUpstreamProxyAuth::Password {
        username,
        keychain_id,
        plaintext_password,
    } = proxy.auth
    {
        let password = match plaintext_password {
            Some(password) => Some(password),
            None if keychain_id.is_some() => {
                Some(connection_store.get_saved_upstream_proxy_password(
                    &SavedUpstreamProxyAuth::Password {
                        username: username.clone(),
                        keychain_id,
                        plaintext_password: None,
                    },
                )?)
            }
            None => None,
        };
        // The duplicate persists a fresh protected-store owner during upsert.
        proxy.auth = SavedUpstreamProxyAuth::Password {
            username,
            keychain_id: None,
            plaintext_password: password,
        };
    }
    Ok(SavedUpstreamProxyPolicy::Custom { proxy })
}

fn proxy_hop_auth_target_matches(left: &SavedProxyHop, right: &SavedProxyHop) -> bool {
    left.host == right.host
        && left.port == right.port
        && left.username == right.username
        && left.auth.gssapi_options() == right.auth.gssapi_options()
        && left.auth.uses_empty_password() == right.auth.uses_empty_password()
        && match (
            left.auth.conventional_fallback(),
            right.auth.conventional_fallback(),
        ) {
            (
                SavedAuth::Shared {
                    credential_id: left,
                },
                SavedAuth::Shared {
                    credential_id: right,
                },
            ) => left == right,
            (SavedAuth::Password { .. }, SavedAuth::Password { .. })
            | (SavedAuth::KeyboardInteractive, SavedAuth::KeyboardInteractive)
            | (SavedAuth::Agent, SavedAuth::Agent) => true,
            (
                SavedAuth::Key {
                    key_path: left_path,
                    ..
                },
                SavedAuth::Key {
                    key_path: right_path,
                    ..
                },
            ) => left_path == right_path,
            (
                SavedAuth::Certificate {
                    key_path: left_key_path,
                    cert_path: left_cert_path,
                    ..
                },
                SavedAuth::Certificate {
                    key_path: right_key_path,
                    cert_path: right_cert_path,
                    ..
                },
            ) => left_key_path == right_key_path && left_cert_path == right_cert_path,
            (
                SavedAuth::ManagedKey {
                    key_id: left_key_id,
                    ..
                },
                SavedAuth::ManagedKey {
                    key_id: right_key_id,
                    ..
                },
            ) => left_key_id == right_key_id,
            _ => false,
        }
}

pub fn saved_ssh_login_credential_missing(
    store: &ConnectionStore,
    connection: &SavedConnection,
) -> bool {
    let missing = |auth: &SavedAuth| {
        auth.shared_credential_id().is_some_and(|id| {
            store
                .ssh_login_credential(id)
                .is_none_or(|credential| credential.validate().is_err())
        })
    };
    if missing(&connection.auth) {
        return true;
    }
    if connection.proxy_command.is_some() {
        return false;
    }
    if connection.proxy_chain.is_empty() {
        connection
            .options
            .jump_host
            .as_deref()
            .and_then(|id| store.get(id))
            .is_some_and(|jump| missing(&jump.auth))
    } else {
        connection.proxy_chain.iter().any(|hop| missing(&hop.auth))
    }
}

pub enum SavedSshOpen {
    MissingLoginCredential,
    Authenticate {
        connection: SavedConnection,
        message_key: &'static str,
    },
    Connect {
        config: SshConfig,
        title: String,
    },
}

/// Read the primary password once. Only a fixed message key crosses the
/// worker boundary; a store error can contain account or filesystem details.
pub fn saved_ssh_config_for_open(
    store: &ConnectionStore,
    settings: &oxideterm_settings::PersistedSettings,
    connection: &SavedConnection,
) -> Result<SshConfig, &'static str> {
    use crate::saved_auth::SavedPasswordLoadError;
    let auth = if crate::configuration::connection_has_unloaded_keychain_password(connection) {
        let password = store
            .get_saved_auth_password_optional(&connection.auth)
            .map_err(|error| SavedPasswordLoadError::from_store_error(&error).message_key())?
            .ok_or_else(|| SavedPasswordLoadError::NotFound.message_key())?;
        Some(AuthMethod::password_secret(password.into_zeroizing()))
    } else {
        None
    };
    oxideterm_session_adapter::ssh_config_from_saved_connection_with_auth(
        store, settings, connection, auth,
    )
    .ok_or("ssh.form.saved_config_unavailable")
}

pub fn prepare_saved_ssh_open(
    store: &ConnectionStore,
    settings: &oxideterm_settings::PersistedSettings,
    id: &str,
    open_sftp_override: bool,
) -> Option<(SavedSshOpen, bool)> {
    Some(prepare_ssh_member(
        store,
        settings,
        store.get(id)?,
        open_sftp_override,
    ))
}

pub(crate) fn prepare_ssh_member(
    store: &ConnectionStore,
    settings: &oxideterm_settings::PersistedSettings,
    connection: &SavedConnection,
    open_sftp_override: bool,
) -> (SavedSshOpen, bool) {
    let open_sftp = connection.options.ssh_tools.sftp
        && (open_sftp_override
            || connection
                .options
                .resolves_open_sftp_on_connect(settings.sftp.auto_open_on_connect));
    let plan = match saved_ssh_config_for_open(store, settings, connection) {
        Ok(config) if !saved_connection_requires_credentials(Some(&config)) => {
            SavedSshOpen::Connect {
                config,
                title: connection.name.clone(),
            }
        }
        Err(_) if saved_ssh_login_credential_missing(store, connection) => {
            SavedSshOpen::MissingLoginCredential
        }
        result => SavedSshOpen::Authenticate {
            connection: connection.clone(),
            message_key: result
                .err()
                .unwrap_or("sessionManager.edit_properties.password_required"),
        },
    };
    (plan, open_sftp)
}

fn saved_connection_requires_credentials(config: Option<&SshConfig>) -> bool {
    config.is_none_or(|config| matches!(config.auth, AuthMethod::Password { prompt: true, .. }))
}

#[cfg(test)]
mod saved_connection_open_tests {
    use super::*;

    #[test]
    fn shared_login_missing_from_saved_jump_is_reported_for_open_and_test() {
        use crate::session_manager::{SavedSshTest, prepare_saved_ssh_test};
        use std::io::Write;
        let mut file = tempfile::NamedTempFile::new().unwrap();
        file.write_all(br#"{"connections":[{"id":"app","name":"Application","host":"app.test","port":22,"username":"operator","auth":{"type":"agent"},"proxy_chain":[{"host":"gateway.test","port":22,"username":"gateway-user","auth":{"type":"shared","credential_id":"removed-login"}}],"created_at":"2026-01-01T00:00:00Z"}]}"#).unwrap();
        let store = ConnectionStore::load_read_only(file.path()).unwrap();
        let settings = Default::default();
        assert!(matches!(
            prepare_saved_ssh_open(&store, &settings, "app", false),
            Some((SavedSshOpen::MissingLoginCredential, _))
        ));
        let i18n = oxideterm_i18n::I18n::default();
        assert!(
            matches!(prepare_saved_ssh_test(&store, &settings, "app", &i18n), SavedSshTest::Missing(message) if message == i18n.t("settings_view.ssh_login.unavailable"))
        );
    }

    #[test]
    fn missing_credentials_open_the_authentication_form_without_blocking_configured_methods() {
        assert!(saved_connection_requires_credentials(None));
        for (auth, requires_form) in [
            (AuthMethod::password_prompt(), true),
            (AuthMethod::password("fixture-password"), false),
            (AuthMethod::password(""), false),
            (AuthMethod::key("fixture-key", None), false),
            (AuthMethod::Agent, false),
            (AuthMethod::KeyboardInteractive, false),
            (
                AuthMethod::kerberos_preferred(AuthMethod::password_prompt(), None, false),
                false,
            ),
        ] {
            let config = SshConfig {
                auth,
                ..SshConfig::default()
            };
            assert_eq!(
                saved_connection_requires_credentials(Some(&config)),
                requires_form,
                "auth={:?}",
                config.auth
            );
        }
    }

    fn password_proxy_hop(auth: SavedAuth) -> SavedProxyHop {
        SavedProxyHop {
            saved_connection_id: None,
            totp_credential_id: None,
            host: "jump.example.com".to_string(),
            port: 22,
            username: "ops".to_string(),
            auth,
            agent_forwarding: false,
            identity_agent: None,
            agent_forwarding_socket: None,
            legacy_ssh_compatibility: false,
            ssh_algorithms: oxideterm_connections::SshAlgorithmPreferences::default(),
        }
    }

    #[test]
    fn unchanged_mosh_password_edit_preserves_protected_store_reference() {
        let mut form = NewConnectionForm::default();
        form.auth_tab = SshAuthTab::Password;
        form.save_password = true;
        form.saved_password_keychain_id = Some("mosh-password-owner".to_string());

        let auth = saved_mosh_auth_from_form(&mut form);

        assert!(matches!(
                    auth,
                    SavedAuth::Password {
                        keychain_id: Some(keychain_id),
                        plaintext_password: None,

                    ..
        } if keychain_id == "mosh-password-owner"
                ));
        assert!(form.password.is_empty());
    }

    #[test]
    fn replacement_mosh_password_moves_secret_into_save_request() {
        let mut form = NewConnectionForm::default();
        form.auth_tab = SshAuthTab::Password;
        form.password = "replacement-secret".to_string();
        form.save_password = true;
        form.saved_password_keychain_id = Some("mosh-password-owner".to_string());

        let auth = saved_mosh_auth_from_form(&mut form);

        assert!(matches!(
                    auth,
                    SavedAuth::Password {
                        keychain_id: Some(keychain_id),
                        plaintext_password: Some(password),

                    ..
        } if keychain_id == "mosh-password-owner" && password == "replacement-secret"
                ));
        assert!(form.password.is_empty());
    }

    #[test]
    fn mosh_edit_persists_an_entered_password_without_new_profile_checkbox_state() {
        let mut form = NewConnectionForm::default();
        form.mosh_profile_id = Some("mosh-profile".to_string());
        form.auth_tab = SshAuthTab::Password;
        form.password = "replacement-secret".to_string();
        form.save_password = false;

        assert!(mosh_password_draft_is_persistent(&form));
        let auth = saved_mosh_auth_from_form(&mut form);

        assert!(matches!(
                    auth,
                    SavedAuth::Password {
                        keychain_id: None,
                        plaintext_password: Some(password),

                    ..
        } if password == "replacement-secret"
                ));
        assert!(form.password.is_empty());
    }

    #[test]
    fn saved_mosh_proxy_chain_becomes_bootstrap_route() {
        let directory = tempfile::tempdir().unwrap();
        let store = ConnectionStore::load(directory.path().join("connections.json")).unwrap();
        let mut profile = oxideterm_connections::MoshProfile::new(
            "Mosh through jump",
            "target.example.com",
            22,
            "ops",
            SavedAuth::Agent,
        );
        profile.proxy_chain = vec![password_proxy_hop(SavedAuth::Password {
            empty_password: false,

            keychain_id: Some("jump-password-owner".to_string()),
            plaintext_password: None,
        })];

        let config = runtime_mosh_config_from_saved(
            &store,
            &profile,
            SavedMoshProfileRuntimeSecrets {
                auth: None,
                proxy_chain: vec![Some(SecretString::from("jump-password"))],
            },
            None,
        )
        .expect("Mosh bootstrap route");

        assert_eq!(config.proxy_chain.as_ref().map(Vec::len), Some(1));
        assert_eq!(
            config.proxy_chain.as_ref().unwrap()[0].host,
            "jump.example.com"
        );
        assert!(!format!("{config:?}").contains("jump-password"));
    }

    #[test]
    fn unchanged_edited_proxy_hop_preserves_its_keychain_reference() {
        let persisted_proxy_chain = vec![password_proxy_hop(SavedAuth::Password {
            empty_password: false,

            keychain_id: Some("persisted-proxy-password".to_string()),
            plaintext_password: None,
        })];
        let mut edited_proxy_chain = vec![password_proxy_hop(SavedAuth::Password {
            empty_password: false,

            keychain_id: None,
            plaintext_password: Some(SecretString::default()),
        })];

        preserve_edited_proxy_hop_auth(
            &mut edited_proxy_chain,
            &persisted_proxy_chain,
            vec![EditedProxyHopSource {
                persisted_proxy_hop_index: Some(0),
                has_explicit_secret_draft: false,
            }],
            vec![None],
            "missing proxy credentials",
        )
        .unwrap();

        assert!(matches!(
                    &edited_proxy_chain[0].auth,
                    SavedAuth::Password {
                        keychain_id: Some(keychain_id),
                        plaintext_password: None,

                    ..
        } if keychain_id == "persisted-proxy-password"
                ));
    }

    #[test]
    fn saved_proxy_hop_added_during_edit_uses_its_independent_auth_copy() {
        let mut edited_proxy_chain = vec![password_proxy_hop(SavedAuth::Password {
            empty_password: false,

            keychain_id: None,
            plaintext_password: Some(SecretString::default()),
        })];

        preserve_edited_proxy_hop_auth(
            &mut edited_proxy_chain,
            &[],
            vec![EditedProxyHopSource {
                persisted_proxy_hop_index: None,
                has_explicit_secret_draft: false,
            }],
            vec![Some(SavedAuth::Password {
                empty_password: false,

                keychain_id: None,
                plaintext_password: Some(SecretString::from("copied-proxy-secret")),
            })],
            "missing proxy credentials",
        )
        .unwrap();

        assert!(matches!(
                    &edited_proxy_chain[0].auth,
                    SavedAuth::Password {
                        keychain_id: None,
                        plaintext_password: Some(password),

                    ..
        } if password == "copied-proxy-secret"
                ));
    }

    #[test]
    fn edited_proxy_hop_never_reuses_credentials_for_another_host() {
        let persisted_proxy_chain = vec![password_proxy_hop(SavedAuth::Password {
            empty_password: false,

            keychain_id: Some("persisted-proxy-password".to_string()),
            plaintext_password: None,
        })];
        let mut edited_hop = password_proxy_hop(SavedAuth::Password {
            empty_password: false,

            keychain_id: None,
            plaintext_password: Some(SecretString::default()),
        });
        edited_hop.host = "other.example.com".to_string();

        let error = preserve_edited_proxy_hop_auth(
            std::slice::from_mut(&mut edited_hop),
            &persisted_proxy_chain,
            vec![EditedProxyHopSource {
                persisted_proxy_hop_index: Some(0),
                has_explicit_secret_draft: false,
            }],
            vec![None],
            "missing proxy credentials",
        )
        .unwrap_err();

        assert_eq!(error.to_string(), "missing proxy credentials");
    }
}
