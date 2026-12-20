// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::plugin_ui;
use oxideterm_connections::ConnectionStore;
use oxideterm_discovery::{
    DiscoveryOpenObserver, DiscoveryOrigin, DiscoveryPendingOpen, DiscoveryService,
};
use oxideterm_gpui_connections::NewConnectionForm;
use oxideterm_gpui_connections::SshAuthTab;
use oxideterm_settings::{DiscoverySshAuth, DiscoverySshPreferences};

pub struct DiscoveryOpenFlow {
    cleanup: InstanceCleanup,
    seen: HashSet<String>,
    selection: Option<(String, String)>,
    origin: DiscoveryOrigin,
    validity: CancellationToken,
}

pub enum OpenStep {
    Choose {
        title: String,
        continuation: String,
        options: Vec<DiscoveryOption>,
    },
    Ready(DiscoveryLaunch),
}

pub enum ReconnectDecision {
    Reuse,
    ConfirmSeparate,
    Separate,
}

impl PluginWorkspaceEntity {
    pub fn begin_discovery_open(
        &mut self,
        process: &DiscoveryProcess,
        origin: DiscoveryOrigin,
        validity: CancellationToken,
        tracking: DiscoveryPendingOpen,
    ) -> DiscoveryOpenFlow {
        let instance_id = &origin.instance_id;
        let lifetime = Arc::new(());
        self.register_discovery_instance(
            instance_id.clone(),
            OpenInstance {
                plugin: process.plugin.clone(),
                generation: process.generation,
                target: origin.target_id.clone(),
                provider: process.definition.id.clone(),
                source: origin.source_id.clone(),
                cancel: validity.clone(),
                terminal: None,
                cleanup: None,
                owner: Arc::downgrade(&lifetime),
                host_ssh: None,
            },
        );
        let cleanup = InstanceCleanup {
            _lifetime: lifetime,
            process: process.clone(),
            source_id: origin.source_id.clone(),
            instance_id: instance_id.clone(),
            stage: CleanupStage::None,
            tracking: Some(tracking),
        };
        DiscoveryOpenFlow {
            cleanup,
            origin,
            validity,
            seen: HashSet::new(),
            selection: None,
        }
    }

    pub fn discovery_terminal_path(&self, process: &DiscoveryProcess) -> Option<PathBuf> {
        if process.live.is_cancelled()
            || self.runtime_generations.get(&process.plugin) != Some(&process.generation)
        {
            return None;
        }
        let plugin = self
            .registry()
            .plugins()
            .iter()
            .find(|p| p.manifest.id == process.plugin)?;
        plugin_runtime::resolve_process_runtime_entry(
            &plugin.install_dir,
            process.definition.terminal_entry.as_deref()?,
        )
        .ok()
    }
}

impl DiscoveryOpenFlow {
    pub fn current(&self) -> bool {
        !self.validity.is_cancelled()
            && !self.cleanup.process.live.is_cancelled()
            && self.origin.can_handshake()
    }

    pub fn choose(&mut self, continuation: String, option: &DiscoveryOption) {
        self.selection = Some((continuation, option.id.clone()));
    }

    pub async fn prepare(
        &mut self,
        source: &DiscoverySource,
        discovery: &DiscoveryService,
        locale: oxideterm_i18n::Locale,
        op_token: &CancellationToken,
    ) -> Result<OpenStep, DiscoveryFailure> {
        let process = &self.cleanup.process;
        if !self.current() || !process.bound_to(source) || source.id != self.origin.source_id {
            return Err(DiscoveryFailure::StaleTarget);
        }
        let (continuation, option_id) = self.selection.take().unzip();
        let request = DiscoveryRequest::PrepareOpen {
            instance_id: self.origin.instance_id.clone(),
            target_id: self.origin.target_id.clone(),
            config: source.config.clone(),
            continuation,
            option_id,
        };
        self.cleanup.stage = CleanupStage::Choosing;
        let response = process
            .call_cancellable(
                &source.id,
                request,
                NATIVE_PLUGIN_LIFECYCLE_TIMEOUT,
                Some(op_token.clone()),
            )
            .await;
        let open = match response {
            Ok(DiscoveryReply::Open(open)) => open,
            failure => {
                if !self.current() {
                    return Err(DiscoveryFailure::StaleTarget);
                }
                let reason = failure.err().unwrap_or(DiscoveryFailure::InvalidResponse);
                discovery.report_failure(&source.id, self.origin.epoch, reason.clone());
                return Err(reason);
            }
        };
        match open {
            DiscoveryOpen::Choose {
                title_key,
                continuation,
                options,
            } => {
                if !self.current() {
                    return Err(DiscoveryFailure::StaleTarget);
                }
                if !self.seen.insert(continuation.clone()) {
                    return Err(DiscoveryFailure::InvalidResponse);
                }
                let translations = &process.definition.form.translations;
                let title = translations
                    .get(plugin_ui::native_plugin_locale_tag(locale))
                    .or_else(|| translations.get("en"))
                    .and_then(|messages| messages.get(title_key.trim_start_matches('@')))
                    .cloned()
                    .unwrap_or(title_key);
                Ok(OpenStep::Choose {
                    title,
                    continuation,
                    options,
                })
            }
            DiscoveryOpen::Ready { owner, launch } => {
                // Set the cleanup obligation before checking whether the target is still current.
                self.cleanup.stage = match owner {
                    DiscoveryOwner::Host => CleanupStage::None,
                    DiscoveryOwner::Provider => CleanupStage::Provider,
                };
                if !self.current() {
                    return Err(DiscoveryFailure::StaleTarget);
                }
                Ok(OpenStep::Ready(launch))
            }
        }
    }

    pub fn reconnect(
        &self,
        previous: &DiscoveryOrigin,
        launch: &DiscoveryLaunch,
    ) -> ReconnectDecision {
        let comparison = match launch {
            DiscoveryLaunch::Ssh {
                session_identity, ..
            } => previous.same_access_identity(
                &self
                    .origin
                    .clone()
                    .with_session_identity(session_identity.clone()),
            ),
            DiscoveryLaunch::Terminal { .. } => None,
        };
        match comparison {
            Some(true) => ReconnectDecision::Reuse,
            Some(false) if !self.seen.is_empty() => ReconnectDecision::Separate,
            _ => ReconnectDecision::ConfirmSeparate,
        }
    }

    pub fn attach_terminal(
        self,
        plugins: &mut PluginWorkspaceEntity,
        terminal: SharedTerminalSession,
        lease: oxideterm_discovery::DiscoveryLease,
    ) -> Result<(), DiscoveryFailure> {
        plugins.attach_discovery_terminal(&self.origin.instance_id, terminal, self.cleanup, lease)
    }

    pub fn ssh_form(
        self,
        plugins: &mut PluginWorkspaceEntity,
        store: &ConnectionStore,
        prefs: &DiscoverySshPreferences,
        request: DiscoverySshRequest,
    ) -> Result<(NewConnectionForm, bool), &'static str> {
        let DiscoverySshRequest {
            endpoint,
            login,
            allow_reuse_on_open,
            asset_session,
            session_identity,
            title,
            passphrase,
            reconnect_from,
            open_request,
            observer,
        } = request;
        let (host, port) = (endpoint.host, endpoint.port.get());
        let use_preset = can_connect_with_preset(prefs, login.as_deref());
        let mut form = NewConnectionForm::default();
        apply_discovered_ssh_preferences(prefs, &mut form, store, passphrase)?;
        form.host = host.clone();
        form.port = port.to_string();
        form.name = title;
        form.username = login.clone().unwrap_or_default();
        form.save_connection = false;
        form.save_password = false;
        let mut cleanup = self.cleanup;
        let instance_id = self.origin.instance_id.clone();
        let live = cleanup.process.live.clone();
        let host_owned = matches!(cleanup.stage, CleanupStage::None);
        // A host-owned transport keeps its source reservation without retaining the plugin runtime.
        let resources: Arc<dyn Send + Sync> = if host_owned {
            Arc::new((cleanup._lifetime.clone(), cleanup.tracking.take()))
        } else {
            Arc::new(cleanup)
        };
        let mut origin = self
            .origin
            .with_instance(instance_id.clone(), self.validity, resources)
            .with_directory_reuse(allow_reuse_on_open, live)
            .with_asset_session(asset_session)
            .with_session_identity(session_identity)
            .with_open_request(open_request, observer)
            .with_endpoint(host, port, login);
        origin.reconnect_from = reconnect_from;
        if host_owned {
            plugins.mark_discovery_ssh(&instance_id, origin.observe_establishment());
        }
        form.discovery_origin = Some(origin);
        Ok((form, use_preset))
    }
}

pub struct DiscoverySshRequest {
    pub endpoint: DiscoveryEndpoint,
    pub login: Option<String>,
    pub allow_reuse_on_open: bool,
    pub asset_session: bool,
    pub session_identity: Option<String>,
    pub title: String,
    pub passphrase: Option<zeroize::Zeroizing<String>>,
    pub reconnect_from: Option<(String, String)>,
    pub open_request: Arc<()>,
    pub observer: Option<Arc<dyn DiscoveryOpenObserver>>,
}

fn apply_discovered_ssh_preferences(
    prefs: &DiscoverySshPreferences,
    form: &mut NewConnectionForm,
    store: &ConnectionStore,
    passphrase: Option<zeroize::Zeroizing<String>>,
) -> Result<(), &'static str> {
    if let Some(id) = &prefs.shared_credential_id {
        store
            .ssh_login_credential(id)
            .and_then(|c| c.validate().ok())
            .ok_or("settings_view.ssh_login.unavailable")?;
        form.select_login_credential(Some(id.clone()));
        form.identity_agent = prefs.identity_agent.clone().unwrap_or_default();
    } else {
        form.select_login_credential(None);
        form.auth_tab = match &prefs.auth {
            DiscoverySshAuth::Password => SshAuthTab::Password,
            DiscoverySshAuth::DefaultKey => SshAuthTab::DefaultKey,
            DiscoverySshAuth::KeyFile(path) => {
                form.key_path.clone_from(path);
                SshAuthTab::SshKey
            }
            DiscoverySshAuth::Certificate {
                key_path,
                cert_path,
            } => {
                form.key_path.clone_from(key_path);
                form.cert_path.clone_from(cert_path);
                SshAuthTab::Certificate
            }
            DiscoverySshAuth::ManagedKey(id) => {
                store
                    .managed_ssh_key_metadata(id)
                    .map_err(|_| "ssh.form.managed_key_required")?;
                form.managed_key_id.clone_from(id);
                SshAuthTab::ManagedKey
            }
            DiscoverySshAuth::Agent => {
                form.identity_agent = prefs.identity_agent.clone().unwrap_or_default();
                SshAuthTab::Agent
            }
            DiscoverySshAuth::TwoFactor => SshAuthTab::TwoFactor,
        };
        if let Some(mut passphrase) = passphrase {
            form.passphrase = std::mem::take(&mut *passphrase);
        }
    }
    if let Some(id) = &prefs.totp_credential_id
        && !store
            .totp_credentials()
            .iter()
            .any(|entry| entry.enabled && entry.id == *id)
    {
        return Err("settings_view.totp.unavailable");
    }
    form.totp_credential_id
        .clone_from(&prefs.totp_credential_id);
    Ok(())
}

fn can_connect_with_preset(prefs: &DiscoverySshPreferences, login: Option<&str>) -> bool {
    prefs.skip_connection_form && login.is_some_and(|name| !name.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_gpui_connections::{
        configuration::RuntimeSecretHandoff, conversion::build_ssh_config,
    };

    #[test]
    fn discovery_ssh_preset_resolves_shared_login_and_checks_totp() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("connections.json");
        std::fs::write(&path, serde_json::json!({"ssh_login_credentials":[{
            "id":"source-login","name":"Source login","revision":"first","auth":{"type":"agent"}
        }],"totp_credentials":[{
            "id":"gateway-mfa","name":"Gateway MFA","enabled":true,
            "parameters":{"algorithm":"Sha1","digits":6,"period":30},
            "prompt_pattern":"OTP","updated_at":"2026-01-01T00:00:00Z","secret_revision":"fixture"
        }]}).to_string()).unwrap();
        let store = ConnectionStore::load_read_only(&path).unwrap();
        let mut prefs = DiscoverySshPreferences {
            auth: DiscoverySshAuth::TwoFactor,
            totp_credential_id: Some("gateway-mfa".into()),
            skip_connection_form: true,
            ..Default::default()
        };
        let login = Some("alice@ops@asset");
        assert!(can_connect_with_preset(&prefs, login));
        assert!(!can_connect_with_preset(
            &DiscoverySshPreferences::default(),
            login
        ));
        assert!(!can_connect_with_preset(&prefs, None));
        let mut form = NewConnectionForm::default();
        form.host = "gateway.example".into();
        form.username = "alice@ops@asset".into();
        apply_discovered_ssh_preferences(&prefs, &mut form, &store, None).unwrap();
        let (config, _) = build_ssh_config(
            &mut form,
            &store,
            &Default::default(),
            &Default::default(),
            RuntimeSecretHandoff::Move,
        )
        .unwrap();
        assert!(matches!(
            config.auth,
            oxideterm_ssh::AuthMethod::KeyboardInteractive
        ));
        assert_eq!(config.totp.unwrap().credential_id, "gateway-mfa");
        for (auth, certificate) in [
            (DiscoverySshAuth::KeyFile("fixture/key".into()), false),
            (
                DiscoverySshAuth::Certificate {
                    key_path: "fixture/key".into(),
                    cert_path: "fixture/cert.pub".into(),
                },
                true,
            ),
        ] {
            prefs.auth = auth;
            apply_discovered_ssh_preferences(
                &prefs,
                &mut form,
                &store,
                Some(zeroize::Zeroizing::new("fixture-unlock".into())),
            )
            .unwrap();
            let (config, _) = build_ssh_config(
                &mut form,
                &store,
                &Default::default(),
                &Default::default(),
                RuntimeSecretHandoff::Move,
            )
            .unwrap();
            match config.auth {
                oxideterm_ssh::AuthMethod::Key {
                    key_path,
                    passphrase,
                } if !certificate => {
                    assert_eq!(key_path, "fixture/key");
                    assert_eq!(passphrase.unwrap().as_str(), "fixture-unlock");
                }
                oxideterm_ssh::AuthMethod::Certificate {
                    key_path,
                    cert_path,
                    passphrase,
                } if certificate => {
                    assert_eq!(
                        (key_path.as_str(), cert_path.as_str()),
                        ("fixture/key", "fixture/cert.pub")
                    );
                    assert_eq!(passphrase.unwrap().as_str(), "fixture-unlock");
                }
                _ => panic!("discovery lost the selected key source"),
            }
            assert_eq!(config.totp.unwrap().credential_id, "gateway-mfa");
        }
        prefs.shared_credential_id = Some("source-login".into());
        prefs.passphrase_revision = Some(uuid::Uuid::new_v4());
        assert!(prefs.passphrase_account("inventory").is_none());
        apply_discovered_ssh_preferences(
            &prefs,
            &mut form,
            &store,
            Some(zeroize::Zeroizing::new("old local passphrase".into())),
        )
        .unwrap();
        assert!(form.passphrase.is_empty());
        let (config, _) = build_ssh_config(
            &mut form,
            &store,
            &Default::default(),
            &Default::default(),
            RuntimeSecretHandoff::Move,
        )
        .unwrap();
        assert!(
            matches!(config.auth, oxideterm_ssh::AuthMethod::Shared(binding) if binding.credential_id() == "source-login")
        );
        assert_eq!(config.totp.unwrap().credential_id, "gateway-mfa");
        prefs.shared_credential_id = Some("absent".into());
        assert_eq!(
            apply_discovered_ssh_preferences(&prefs, &mut form, &store, None),
            Err("settings_view.ssh_login.unavailable")
        );
        prefs.shared_credential_id = None;
        prefs.totp_credential_id = Some("removed-mfa".into());
        assert_eq!(
            apply_discovered_ssh_preferences(&prefs, &mut form, &store, None),
            Err("settings_view.totp.unavailable")
        );
    }
}
