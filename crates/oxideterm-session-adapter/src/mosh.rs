use oxideterm_connections::{
    ConnectionStore, SavedAuth, SavedMoshProfileRuntimeSecrets, SecretString,
};
use oxideterm_ssh::{AuthMethod, ProxyHopConfig, SshConfig};

pub fn auth_method_from_bootstrap_secret(
    store: &ConnectionStore,
    auth: &SavedAuth,
    secret: Option<SecretString>,
) -> Option<AuthMethod> {
    if let SavedAuth::KerberosPreferred {
        server_identity,
        delegate_credentials,
        fallback,
    } = auth
    {
        return Some(AuthMethod::kerberos_preferred(
            auth_method_from_bootstrap_secret(store, fallback, secret)?,
            server_identity.clone(),
            *delegate_credentials,
        ));
    }
    let secret = secret.map(SecretString::into_zeroizing);
    Some(match auth {
        SavedAuth::Password { .. } => AuthMethod::password_secret(secret?),
        SavedAuth::Key { key_path, .. } => AuthMethod::key_secret(key_path.clone(), secret),
        SavedAuth::ManagedKey { key_id, .. } => {
            AuthMethod::managed_key_secret(key_id.clone(), secret)
        }
        SavedAuth::Certificate {
            key_path,
            cert_path,
            ..
        } => AuthMethod::certificate_secret(key_path.clone(), cert_path.clone(), secret),
        SavedAuth::Shared { .. } if secret.is_none() => {
            crate::auth_method_from_saved_auth(store, auth)?
        }
        SavedAuth::Shared { .. } => return None,
        SavedAuth::KeyboardInteractive => AuthMethod::KeyboardInteractive,
        SavedAuth::Agent => AuthMethod::Agent,
        SavedAuth::KerberosPreferred { .. } => unreachable!("handled above"),
    })
}

pub fn runtime_mosh_config_from_saved(
    store: &ConnectionStore,
    profile: &oxideterm_connections::MoshProfile,
    mut secrets: SavedMoshProfileRuntimeSecrets,
    auth_override: Option<AuthMethod>,
) -> Option<SshConfig> {
    store
        .validate_ssh_login_route(&profile.auth, &profile.proxy_chain)
        .ok()?;
    if auth_override
        .as_ref()
        .is_some_and(|auth| auth.shared_login_credential().is_some() || secrets.auth.is_some())
    {
        return None;
    }
    if secrets.proxy_chain.len() != profile.proxy_chain.len() {
        return None;
    }
    let auth = auth_override
        .or_else(|| auth_method_from_bootstrap_secret(store, &profile.auth, secrets.auth.take()))?;
    let proxy_chain = profile
        .proxy_chain
        .iter()
        .zip(secrets.proxy_chain)
        .map(|(hop, secret)| {
            Some(ProxyHopConfig {
                totp: store.totp_binding(hop.totp_credential_id.as_deref()),
                host: hop.host.clone(),
                port: hop.port,
                username: hop.username.clone(),
                auth: auth_method_from_bootstrap_secret(store, &hop.auth, secret)?,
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
        .collect::<Option<Vec<_>>>()?;
    Some(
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
        }
        .bind_mosh_login_route(profile),
    )
}
