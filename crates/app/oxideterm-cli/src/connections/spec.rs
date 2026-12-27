// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use std::{fs, io::Read};

use oxideterm_connections::{
    ConnectionStore, SaveConnectionRequest, SavedAuth, SavedConnection, SavedProxyHop,
    SecretString, SshChannelStrategy,
};
use serde::Deserialize;
use zeroize::Zeroizing;

use super::{LookupError, match_by_id_or_name};
use crate::{
    args::{ConnectionAuthArg, ConnectionDirectArgs},
    error::{CliError, CliResult},
};

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ConnectionSpec {
    name: Option<String>,
    host: Option<String>,
    port: Option<u16>,
    username: Option<String>,
    group: Option<Option<String>>,
    notes: Option<Option<String>>,
    color: Option<Option<String>>,
    #[serde(default)]
    tags: Option<Vec<String>>,
    auth: Option<ConnectionAuthSpec>,
    #[serde(default)]
    clear_kerberos: bool,
    totp_credential: Option<String>,
    #[serde(default)]
    clear_totp_credential: bool,
    #[serde(default)]
    proxy_chain: Option<Vec<ConnectionProxyHopSpec>>,
    agent_forwarding: Option<bool>,
    legacy_ssh_compatibility: Option<bool>,
    ssh_channel_strategy: Option<SshChannelStrategy>,
    post_connect_command: Option<Option<String>>,
    default_project_directory: Option<Option<String>>,
    pre_connect_command: Option<Option<String>>,
}

// Additional metadata is allowed, but options owned by another method must not be ignored.
#[derive(Deserialize)]
#[serde(try_from = "std::collections::BTreeMap<String, serde::de::IgnoredAny>")]
struct AuthExtensions;

impl TryFrom<std::collections::BTreeMap<String, serde::de::IgnoredAny>> for AuthExtensions {
    type Error = &'static str;

    fn try_from(
        fields: std::collections::BTreeMap<String, serde::de::IgnoredAny>,
    ) -> Result<Self, Self::Error> {
        if fields.keys().any(|key| {
            matches!(
                key.as_str(),
                "password"
                    | "password_env"
                    | "save_password"
                    | "key_path"
                    | "cert_path"
                    | "passphrase"
                    | "passphrase_env"
                    | "credential"
                    | "server_identity"
                    | "delegate_credentials"
                    | "fallback"
                    | "empty_password"
            )
        }) {
            return Err("authentication options must match the selected type");
        }
        Ok(Self)
    }
}

#[derive(Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum ConnectionAuthSpec {
    Password {
        password: Option<SecretString>,
        password_env: Option<String>,
        save_password: Option<bool>,
        #[serde(flatten)]
        _extensions: AuthExtensions,
    },
    Key {
        key_path: String,
        passphrase: Option<SecretString>,
        passphrase_env: Option<String>,
        #[serde(flatten)]
        _extensions: AuthExtensions,
    },
    Certificate {
        key_path: String,
        cert_path: String,
        passphrase: Option<SecretString>,
        passphrase_env: Option<String>,
        #[serde(flatten)]
        _extensions: AuthExtensions,
    },
    Agent {
        #[serde(flatten)]
        _extensions: AuthExtensions,
    },
    EmptyPassword {
        #[serde(flatten)]
        _extensions: AuthExtensions,
    },
    LoginCredential {
        credential: String,
        #[serde(flatten)]
        _extensions: AuthExtensions,
    },
    KerberosPreferred {
        server_identity: Option<String>,
        #[serde(default)]
        delegate_credentials: bool,
        fallback: Box<ConnectionAuthSpec>,
        #[serde(flatten)]
        _extensions: AuthExtensions,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConnectionProxyHopSpec {
    host: String,
    port: Option<u16>,
    username: String,
    auth: Option<ConnectionAuthSpec>,
    #[serde(default)]
    clear_kerberos: bool,
    totp_credential: Option<String>,
    #[serde(default)]
    clear_totp_credential: bool,
    agent_forwarding: Option<bool>,
    legacy_ssh_compatibility: Option<bool>,
}

pub(super) fn read_connection_spec(path: &str, json: bool) -> CliResult<ConnectionSpec> {
    let contents = fs::read_to_string(path)
        .map(Zeroizing::new)
        .map_err(|error| {
            CliError::new(
                "connection_spec_read_failed",
                format!("failed to read connection spec {path}: {error}"),
                json,
            )
        })?;
    serde_json::from_str::<ConnectionSpec>(&contents).map_err(|error| {
        CliError::new(
            "connection_spec_parse_failed",
            format!("failed to parse connection spec {path}: {error}"),
            json,
        )
    })
}

pub(super) fn connection_spec_from_direct_args(
    args: ConnectionDirectArgs,
    json: bool,
) -> CliResult<Option<ConnectionSpec>> {
    if !args.has_values() {
        return Ok(None);
    }
    let auth = direct_auth_spec(&args, json)?;
    Ok(Some(ConnectionSpec {
        name: args.name,
        host: args.host,
        port: args.port,
        username: args.username,
        group: args.group.map(Some),
        notes: args.notes.map(Some),
        color: args.color.map(Some),
        tags: (!args.tags.is_empty()).then_some(args.tags),
        auth,
        clear_kerberos: args.clear_kerberos,
        totp_credential: args.totp_credential,
        clear_totp_credential: args.clear_totp_credential,
        proxy_chain: None,
        agent_forwarding: args.agent_forwarding,
        legacy_ssh_compatibility: args.legacy_ssh_compatibility,
        ssh_channel_strategy: None,
        post_connect_command: args.post_connect_command.map(Some),
        default_project_directory: args.default_project_directory.map(Some),
        pre_connect_command: args.pre_connect_command.map(Some),
    }))
}

pub(super) fn connection_request_from_spec(
    spec: ConnectionSpec,
    existing: Option<&SavedConnection>,
    store: &ConnectionStore,
    json: bool,
) -> CliResult<SaveConnectionRequest<oxideterm_connections::SshToolPreferences<bool>>> {
    if spec.port == Some(0)
        || spec
            .proxy_chain
            .as_ref()
            .is_some_and(|hops| hops.iter().any(|hop| hop.port == Some(0)))
    {
        return Err(CliError::new(
            "connection_spec_invalid",
            "SSH target and proxy ports must be in the range 1..=65535",
            json,
        ));
    }
    let name = required_or_existing(
        spec.name,
        existing.map(|connection| &connection.name),
        "name",
        json,
    )?;
    let host = required_or_existing(
        spec.host,
        existing.map(|connection| &connection.host),
        "host",
        json,
    )?;
    let username = required_or_existing(
        spec.username,
        existing.map(|connection| &connection.username),
        "username",
        json,
    )?;
    let auth = resolve_auth(
        spec.auth,
        spec.clear_kerberos,
        existing.map(|connection| &connection.auth),
        store,
        json,
    )?;
    let proxy_chain = match spec.proxy_chain {
        Some(proxy_chain) => proxy_chain
            .into_iter()
            .enumerate()
            .map(|(index, hop)| {
                let previous = existing.and_then(|connection| connection.proxy_chain.get(index));
                saved_proxy_hop_from_spec(hop, previous, store, json)
            })
            .collect::<CliResult<Vec<_>>>()?,
        None => existing
            .map(|connection| connection.proxy_chain.clone())
            .unwrap_or_default(),
    };
    store
        .validate_ssh_login_route(&auth, &proxy_chain)
        .map_err(|error| crate::error::runtime_error(error, json))?;
    let same_endpoint = existing.filter(|connection| {
        connection.host == host
            && connection.username == username
            && spec.port.is_none_or(|port| port == connection.port)
    });
    Ok(SaveConnectionRequest {
        totp_credential_id: resolve_totp_credential(
            store,
            spec.totp_credential.as_deref(),
            spec.clear_totp_credential,
            same_endpoint.and_then(|connection| connection.options.totp_credential_id.as_deref()),
            json,
        )?,
        id: existing.map(|connection| connection.id.clone()),
        name,
        group: spec
            .group
            .unwrap_or_else(|| existing.and_then(|connection| connection.group.clone())),
        notes: spec
            .notes
            .unwrap_or_else(|| existing.and_then(|connection| connection.notes.clone())),
        host,
        port: spec.port.unwrap_or_else(|| {
            existing
                .map(|connection| connection.port)
                .unwrap_or(default_connection_port())
        }),
        username,
        auth,
        proxy_chain,
        upstream_proxy: existing
            .map(|connection| connection.upstream_proxy.clone())
            .unwrap_or_default(),
        proxy_command: existing.and_then(|connection| connection.proxy_command.clone()),
        color: spec
            .color
            .unwrap_or_else(|| existing.and_then(|connection| connection.color.clone())),
        icon_background_color: existing
            .and_then(|connection| connection.icon_background_color.clone()),
        icon: existing.and_then(|connection| connection.icon.clone()),
        tags: spec.tags.unwrap_or_else(|| {
            existing
                .map(|connection| connection.tags.clone())
                .unwrap_or_default()
        }),
        connect_timeout_seconds: existing
            .map(|connection| connection.options.effective_connect_timeout_seconds())
            .unwrap_or(oxideterm_connections::DEFAULT_SSH_CONNECT_TIMEOUT_SECONDS),
        keep_alive_interval_seconds: existing
            .map(|connection| connection.options.effective_keep_alive_interval_seconds())
            .unwrap_or(oxideterm_connections::DEFAULT_SSH_KEEP_ALIVE_INTERVAL_SECONDS),
        keep_alive_count_max: existing
            .map(|connection| connection.options.effective_keep_alive_count_max())
            .unwrap_or(oxideterm_connections::DEFAULT_SSH_KEEP_ALIVE_COUNT_MAX),
        agent_forwarding: spec.agent_forwarding.unwrap_or_else(|| {
            existing
                .map(|connection| connection.options.agent_forwarding)
                .unwrap_or(false)
        }),
        identity_agent: existing.and_then(|connection| connection.options.identity_agent.clone()),
        agent_forwarding_socket: existing
            .and_then(|connection| connection.options.agent_forwarding_socket.clone()),
        legacy_ssh_compatibility: spec.legacy_ssh_compatibility.unwrap_or_else(|| {
            existing
                .map(|connection| connection.options.legacy_ssh_compatibility)
                .unwrap_or(false)
        }),
        ssh_algorithms: existing
            .map(|connection| connection.options.ssh_algorithms.clone())
            .unwrap_or_default(),
        dedicated_new_terminal_connection: existing
            .map(|connection| connection.options.dedicated_new_terminal_connection)
            .unwrap_or(false),
        open_sftp_on_connect: oxideterm_connections::SshToolPreferences {
            ssh_config_auth: None,
            sftp_on_connect: existing
                .is_some_and(|connection| connection.options.open_sftp_on_connect),
            ssh_tools: existing
                .map(|connection| connection.options.ssh_tools)
                .unwrap_or_default(),
        },
        ssh_channel_strategy: spec.ssh_channel_strategy.unwrap_or_else(|| {
            existing
                .map(|connection| connection.options.ssh_channel_strategy)
                .unwrap_or_default()
        }),
        x11_forwarding: existing
            .map(|connection| connection.options.x11_forwarding)
            .unwrap_or_default(),
        post_connect_command: spec.post_connect_command.unwrap_or_else(|| {
            existing.and_then(|connection| connection.post_connect_command().map(ToOwned::to_owned))
        }),
        default_project_directory: spec.default_project_directory.unwrap_or_else(|| {
            existing.and_then(|connection| connection.options.default_project_directory.clone())
        }),
        disable_remote_env_detection: existing
            .is_some_and(|connection| connection.options.disable_remote_env_detection),
        pre_connect_command: spec.pre_connect_command.unwrap_or_else(|| {
            existing.and_then(|connection| connection.options.pre_connect_command.clone())
        }),
        terminal: existing
            // Preserve the stored terminal options while resolving CLI overrides from a shared connection.
            .map(|connection| connection.options.terminal.clone())
            .unwrap_or_default(),
    })
}

fn required_or_existing(
    value: Option<String>,
    existing: Option<&String>,
    field: &str,
    json: bool,
) -> CliResult<String> {
    let value = value.or_else(|| existing.cloned()).unwrap_or_default();
    if value.trim().is_empty() {
        return Err(CliError::new(
            "connection_spec_invalid",
            format!("connection spec requires non-empty {field}"),
            json,
        ));
    }
    Ok(value)
}

fn resolve_auth(
    spec: Option<ConnectionAuthSpec>,
    clear_kerberos: bool,
    previous: Option<&SavedAuth>,
    store: &ConnectionStore,
    json: bool,
) -> CliResult<SavedAuth> {
    let previous = if clear_kerberos {
        if matches!(spec, Some(ConnectionAuthSpec::KerberosPreferred { .. })) {
            return Err(CliError::new(
                "connection_spec_invalid",
                "cannot enable and clear Kerberos together",
                json,
            ));
        }
        previous.map(SavedAuth::conventional_fallback)
    } else {
        previous
    };
    match spec {
        Some(auth) => saved_auth_from_connection_spec(auth, previous, store, json),
        None => Ok(previous.cloned().unwrap_or(SavedAuth::Agent)),
    }
}

fn saved_auth_from_connection_spec(
    spec: ConnectionAuthSpec,
    existing_auth: Option<&SavedAuth>,
    store: &ConnectionStore,
    json: bool,
) -> CliResult<SavedAuth> {
    let existing = existing_auth.map(SavedAuth::conventional_fallback);
    let auth = match spec {
        ConnectionAuthSpec::Password {
            password,
            password_env,
            save_password,
            ..
        } => {
            let secret = secret_from_value_or_env(password, password_env, "password", json)?;
            match existing {
                Some(
                    old @ SavedAuth::Password {
                        empty_password: false,
                        ..
                    },
                ) if secret.is_none() => old.clone(),
                _ => SavedAuth::Password {
                    empty_password: false,
                    keychain_id: None,
                    plaintext_password: secret.filter(|_| save_password.unwrap_or(true)),
                },
            }
        }
        ConnectionAuthSpec::Key {
            key_path,
            passphrase,
            passphrase_env,
            ..
        } => {
            let key_path = required_or_existing(Some(key_path), None, "key_path", json)?;
            let secret = secret_from_value_or_env(passphrase, passphrase_env, "passphrase", json)?;
            match existing {
                Some(old @ SavedAuth::Key { key_path: path, .. })
                    if secret.is_none() && path == &key_path =>
                {
                    old.clone()
                }
                _ => SavedAuth::Key {
                    key_path,
                    has_passphrase: secret.is_some(),
                    passphrase_keychain_id: None,
                    plaintext_passphrase: secret,
                },
            }
        }
        ConnectionAuthSpec::Certificate {
            key_path,
            cert_path,
            passphrase,
            passphrase_env,
            ..
        } => {
            let key_path = required_or_existing(Some(key_path), None, "key_path", json)?;
            let cert_path = required_or_existing(Some(cert_path), None, "cert_path", json)?;
            let secret = secret_from_value_or_env(passphrase, passphrase_env, "passphrase", json)?;
            match existing {
                Some(
                    old @ SavedAuth::Certificate {
                        key_path: key,
                        cert_path: cert,
                        ..
                    },
                ) if secret.is_none() && key == &key_path && cert == &cert_path => old.clone(),
                _ => SavedAuth::Certificate {
                    key_path,
                    cert_path,
                    has_passphrase: secret.is_some(),
                    passphrase_keychain_id: None,
                    plaintext_passphrase: secret,
                },
            }
        }
        ConnectionAuthSpec::Agent { .. } => SavedAuth::Agent,
        ConnectionAuthSpec::EmptyPassword { .. } => SavedAuth::Password {
            empty_password: true,
            keychain_id: None,
            plaintext_password: None,
        },
        ConnectionAuthSpec::LoginCredential { credential, .. } => SavedAuth::Shared {
            credential_id: resolve_login_credential(store, &credential, json)?,
        },
        ConnectionAuthSpec::KerberosPreferred {
            server_identity,
            delegate_credentials,
            fallback,
            ..
        } => {
            return Ok(SavedAuth::with_kerberos_preferred(
                saved_auth_from_connection_spec(*fallback, existing, store, json)?,
                server_identity.filter(|identity| !identity.trim().is_empty()),
                delegate_credentials,
            ));
        }
    };
    // A direct method change replaces only the fallback of an existing Kerberos policy.
    Ok(match existing_auth.and_then(SavedAuth::gssapi_options) {
        Some((identity, delegate)) => {
            SavedAuth::with_kerberos_preferred(auth, identity.map(str::to_owned), delegate)
        }
        None => auth,
    })
}

fn resolve_login_credential(store: &ConnectionStore, query: &str, json: bool) -> CliResult<String> {
    match_by_id_or_name(store.ssh_login_credentials(), query, |c| (&c.id, &c.name))
        .map(|credential| credential.id.clone())
        .map_err(|error| match error {
            LookupError::Ambiguous => CliError::new(
                "login_credential_ambiguous",
                "multiple SSH login credentials match this name. Use a credential ID",
                json,
            ),
            LookupError::Missing => CliError::new(
                "login_credential_not_found",
                "SSH login credential was not found",
                json,
            ),
        })
}

fn resolve_totp_credential(
    store: &ConnectionStore,
    query: Option<&str>,
    clear: bool,
    previous: Option<&str>,
    json: bool,
) -> CliResult<Option<String>> {
    let Some(query) = query else {
        return Ok(if clear {
            None
        } else {
            previous.map(str::to_owned)
        });
    };
    if clear {
        return Err(CliError::new(
            "connection_spec_invalid",
            "cannot select and clear a TOTP credential together",
            json,
        ));
    }
    match_by_id_or_name(store.totp_credentials(), query, |c| (&c.id, &c.name))
        .map(|credential| Some(credential.id.clone()))
        .map_err(|error| match error {
            LookupError::Ambiguous => CliError::new(
                "totp_credential_ambiguous",
                "multiple TOTP credentials match this name. Use a credential ID",
                json,
            ),
            LookupError::Missing => CliError::new(
                "totp_credential_not_found",
                "TOTP credential was not found",
                json,
            ),
        })
}

fn saved_proxy_hop_from_spec(
    spec: ConnectionProxyHopSpec,
    previous: Option<&SavedProxyHop>,
    store: &ConnectionStore,
    json: bool,
) -> CliResult<SavedProxyHop> {
    let host = required_or_existing(Some(spec.host), None, "proxy host", json)?;
    let username = required_or_existing(Some(spec.username), None, "proxy username", json)?;
    // Route position alone cannot authorize carrying credentials to another endpoint.
    let previous = previous.filter(|hop| {
        hop.host == host
            && hop.username == username
            && spec.port.is_none_or(|port| port == hop.port)
    });
    if spec.auth.is_none() && previous.is_none() {
        return Err(CliError::new(
            "connection_spec_invalid",
            "a new or changed proxy endpoint requires auth",
            json,
        ));
    }
    let auth = resolve_auth(
        spec.auth,
        spec.clear_kerberos,
        previous.map(|hop| &hop.auth),
        store,
        json,
    )?;
    Ok(SavedProxyHop {
        saved_connection_id: previous
            .filter(|hop| hop.auth == auth)
            .and_then(|hop| hop.saved_connection_id.clone()),
        totp_credential_id: resolve_totp_credential(
            store,
            spec.totp_credential.as_deref(),
            spec.clear_totp_credential,
            previous.and_then(|hop| hop.totp_credential_id.as_deref()),
            json,
        )?,
        host,
        port: spec
            .port
            .or_else(|| previous.map(|hop| hop.port))
            .unwrap_or_else(default_connection_port),
        username,
        auth,
        agent_forwarding: spec
            .agent_forwarding
            .unwrap_or_else(|| previous.is_some_and(|hop| hop.agent_forwarding)),
        identity_agent: previous.and_then(|hop| hop.identity_agent.clone()),
        agent_forwarding_socket: previous.and_then(|hop| hop.agent_forwarding_socket.clone()),
        legacy_ssh_compatibility: spec
            .legacy_ssh_compatibility
            .unwrap_or_else(|| previous.is_some_and(|hop| hop.legacy_ssh_compatibility)),
        ssh_algorithms: previous
            .map(|hop| hop.ssh_algorithms.clone())
            .unwrap_or_default(),
    })
}

fn direct_auth_spec(
    args: &ConnectionDirectArgs,
    json: bool,
) -> CliResult<Option<ConnectionAuthSpec>> {
    // Reject mismatched options before consuming stdin or reading a secret from the environment.
    let conflict = if args.login_credential.is_some()
        && args.auth != Some(ConnectionAuthArg::LoginCredential)
    {
        Some("--login-credential requires --auth login-credential")
    } else if args.has_password_options() && args.auth != Some(ConnectionAuthArg::Password) {
        Some("password options require --auth password")
    } else if args.cert_path.is_some() && args.auth != Some(ConnectionAuthArg::Certificate) {
        Some("--cert-path requires --auth certificate")
    } else if args.has_key_options()
        && !matches!(
            args.auth,
            Some(ConnectionAuthArg::Key | ConnectionAuthArg::Certificate)
        )
    {
        Some("key and passphrase options require --auth key or --auth certificate")
    } else {
        None
    };
    if let Some(message) = conflict {
        return Err(CliError::new(
            "connection_direct_args_invalid",
            message,
            json,
        ));
    }
    Ok(match args.auth {
        Some(ConnectionAuthArg::Agent) => Some(ConnectionAuthSpec::Agent {
            _extensions: AuthExtensions,
        }),
        Some(ConnectionAuthArg::EmptyPassword) => Some(ConnectionAuthSpec::EmptyPassword {
            _extensions: AuthExtensions,
        }),
        Some(ConnectionAuthArg::LoginCredential) => Some(ConnectionAuthSpec::LoginCredential {
            _extensions: AuthExtensions,
            credential: required_direct_value(
                args.login_credential.as_ref(),
                "login-credential",
                json,
            )?,
        }),
        Some(ConnectionAuthArg::Password) => Some(ConnectionAuthSpec::Password {
            _extensions: AuthExtensions,
            password: read_direct_secret(
                args.password_stdin,
                args.password_env.as_deref(),
                "password",
                json,
            )?,
            password_env: None,
            save_password: args.save_password,
        }),
        Some(ConnectionAuthArg::Key) => Some(ConnectionAuthSpec::Key {
            _extensions: AuthExtensions,
            key_path: required_direct_value(args.key_path.as_ref(), "key-path", json)?,
            passphrase: read_direct_secret(
                args.passphrase_stdin,
                args.passphrase_env.as_deref(),
                "passphrase",
                json,
            )?,
            passphrase_env: None,
        }),
        Some(ConnectionAuthArg::Certificate) => Some(ConnectionAuthSpec::Certificate {
            _extensions: AuthExtensions,
            key_path: required_direct_value(args.key_path.as_ref(), "key-path", json)?,
            cert_path: required_direct_value(args.cert_path.as_ref(), "cert-path", json)?,
            passphrase: read_direct_secret(
                args.passphrase_stdin,
                args.passphrase_env.as_deref(),
                "passphrase",
                json,
            )?,
            passphrase_env: None,
        }),
        None => None,
    })
}

fn required_direct_value(value: Option<&String>, field: &str, json: bool) -> CliResult<String> {
    value
        .cloned()
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| {
            CliError::new(
                "connection_direct_args_invalid",
                format!("--{field} is required for the selected connection auth type"),
                json,
            )
        })
}

pub(super) fn read_direct_secret(
    stdin: bool,
    env_var: Option<&str>,
    field: &str,
    json: bool,
) -> CliResult<Option<SecretString>> {
    if stdin && env_var.is_some() {
        return Err(CliError::new(
            "connection_direct_args_invalid",
            format!("--{field}-stdin and --{field}-env are mutually exclusive"),
            json,
        ));
    }
    if stdin {
        let mut value = Zeroizing::new(String::new());
        std::io::stdin()
            .read_to_string(&mut value)
            .map_err(|error| {
                CliError::new(
                    "connection_secret_read_failed",
                    format!("failed to read {field} from stdin: {error}"),
                    json,
                )
            })?;
        while value.ends_with('\n') || value.ends_with('\r') {
            value.pop();
        }
        return Ok(Some(SecretString::from(value)));
    }
    if let Some(env_var) = env_var {
        let value = std::env::var(env_var).map_err(|error| {
            CliError::new(
                "connection_spec_secret_missing",
                format!("failed to read {field} from env var {env_var}: {error}"),
                json,
            )
        })?;
        return Ok(Some(SecretString::from(Zeroizing::new(value))));
    }
    Ok(None)
}

fn secret_from_value_or_env(
    value: Option<SecretString>,
    env_var: Option<String>,
    field: &str,
    json: bool,
) -> CliResult<Option<SecretString>> {
    if value.is_some() && env_var.is_some() {
        return Err(CliError::new(
            "connection_spec_invalid",
            format!("{field} and {field}Env/passwordEnv style references are mutually exclusive"),
            json,
        ));
    }
    if let Some(value) = value {
        return Ok(Some(value));
    }
    if let Some(env_var) = env_var {
        let value = std::env::var(&env_var).map_err(|error| {
            CliError::new(
                "connection_spec_secret_missing",
                format!("failed to read {field} from env var {env_var}: {error}"),
                json,
            )
        })?;
        return Ok(Some(SecretString::from(Zeroizing::new(value))));
    }
    Ok(None)
}

fn default_connection_port() -> u16 {
    22
}

impl ConnectionDirectArgs {
    fn has_password_options(&self) -> bool {
        self.password_stdin || self.password_env.is_some() || self.save_password.is_some()
    }

    fn has_key_options(&self) -> bool {
        self.key_path.is_some() || self.passphrase_stdin || self.passphrase_env.is_some()
    }

    fn has_values(&self) -> bool {
        self.name.is_some()
            || self.host.is_some()
            || self.username.is_some()
            || self.port.is_some()
            || self.group.is_some()
            || self.notes.is_some()
            || self.color.is_some()
            || !self.tags.is_empty()
            || self.auth.is_some()
            || self.clear_kerberos
            || self.login_credential.is_some()
            || self.totp_credential.is_some()
            || self.clear_totp_credential
            || self.has_password_options()
            || self.has_key_options()
            || self.cert_path.is_some()
            || self.agent_forwarding.is_some()
            || self.legacy_ssh_compatibility.is_some()
            || self.post_connect_command.is_some()
            || self.default_project_directory.is_some()
            || self.pre_connect_command.is_some()
    }
}
