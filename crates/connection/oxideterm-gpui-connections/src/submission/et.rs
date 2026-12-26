// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::{
    form_state::{
        et_form_disconnect_timeout, et_form_jumphost_ports, et_form_port, form_from_et_profile,
        parse_et_tunnels, runtime_et_tunnel, ssh_auth_tab_from_saved_auth,
    },
    launch::EtConnectionOptions,
};
use oxideterm_connections::{SaveEtProfileRequest, SavedAuth, SavedEtJumphost, SavedEtTunnel};

pub struct PreparedEtConnect {
    pub config: SshConfig,
    pub title: String,
    pub options: EtConnectionOptions,
}

pub enum SavedEtOpen {
    Missing,
    Invalid(String),
    SupplyCredentials(NewConnectionForm),
    Connect(PreparedEtConnect),
}

pub fn prepare_saved_et_open(
    store: &ConnectionStore,
    id: &str,
    attempt: Option<String>,
    reconnect_id: Option<String>,
    i18n: &I18n,
) -> SavedEtOpen {
    prepare_et_with_secrets(
        store,
        id,
        attempt,
        reconnect_id,
        i18n,
        store.load_et_profile_runtime_secrets(id),
    )
}

pub(crate) fn prepare_et_with_secrets(
    store: &ConnectionStore,
    id: &str,
    attempt: Option<String>,
    reconnect_id: Option<String>,
    i18n: &I18n,
    load: anyhow::Result<oxideterm_connections::SavedEtProfileRuntimeSecrets>,
) -> SavedEtOpen {
    let Some(profile) = store.get_et_profile(id) else {
        return SavedEtOpen::Missing;
    };
    let Ok(mut options) = et_options_from_profile(profile) else {
        return SavedEtOpen::Invalid(i18n.t("et.form.invalid_tunnel"));
    };
    let Some((config, jumphost)) = load
        .ok()
        .and_then(|secrets| runtime_et_config_from_saved(store, profile, secrets, None))
    else {
        let mut draft = form_from_et_profile(profile, i18n.t("ssh.form.ungrouped"));
        draft.standalone_connection_id = reconnect_id;
        draft.error = Some(i18n.t("sessionManager.et_profiles.missing_credentials"));
        draft.field_focused = false;
        return SavedEtOpen::SupplyCredentials(draft);
    };
    options.jumphost = jumphost;
    options.runtime_connection_attempt_id = attempt;
    SavedEtOpen::Connect(PreparedEtConnect {
        config,
        title: profile.name.clone(),
        options,
    })
}

impl ConnectionFlowEntity {
    pub(super) fn submit_et(
        &mut self,
        store: &mut ConnectionStore,
        i18n: &I18n,
        action: NewConnectionSubmitAction,
        cx: &mut Context<Self>,
    ) -> Option<ProfileSubmission<PreparedEtConnect>> {
        let form = self.form.form.as_mut()?;
        let settings = match EtDraftSettings::read(form) {
            Ok(settings) => settings,
            Err(key) => {
                self.set_form_feedback(Some(false), Some(i18n.t(key)), cx);
                return None;
            }
        };
        if let Err(message) = validate_proxy_chain_form(form) {
            self.set_form_feedback(Some(false), Some(message), cx);
            return None;
        }
        let previous = form
            .et_profile_id
            .as_deref()
            .and_then(|id| store.get_et_profile(id));
        if action == NewConnectionSubmitAction::Connect {
            let opened = settings.connect(form, store, i18n);
            let result = match opened {
                Ok(open) => {
                    self.set_form_feedback(
                        Some(true),
                        Some(i18n.t("ssh.form.checking_host_key")),
                        cx,
                    );
                    Some(ProfileSubmission {
                        open: Some(open),
                        persisted: false,
                    })
                }
                Err(message) => {
                    self.set_form_feedback(Some(false), Some(message), cx);
                    None
                }
            };
            return result;
        }

        let proxy_chain = match prepare_saved_bootstrap_proxy_chain(
            form,
            store,
            i18n,
            previous.map_or(&[], |profile| profile.proxy_chain.as_slice()),
        ) {
            Ok(chain) => chain,
            Err(error) => {
                self.set_form_feedback(Some(false), Some(error.to_string()), cx);
                return None;
            }
        };
        // Only explicit new passwords may cross into a changed target identity.
        if previous.is_some_and(|profile| {
            profile.host != settings.host
                || profile.ssh_port != settings.ssh_port
                || profile.username != settings.username
        }) {
            form.saved_password_keychain_id = None;
        }
        let auth_override = (action == NewConnectionSubmitAction::SaveAndConnect
            && form.auth_tab == SshAuthTab::Password
            && !et_password_draft_is_persistent(form))
        .then(|| runtime_et_auth_from_form(form));
        let request = settings.save_request(form, previous, proxy_chain, i18n);
        let (profile, secrets) = match store.upsert_et_profile_with_runtime_secrets(request) {
            Ok(saved) => saved,
            Err(error) => {
                self.profile_error(i18n, "et.form.save_failed", error, cx);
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

        let open = match (
            runtime_et_config_from_saved(store, &profile, secrets, auth_override),
            et_options_from_profile(&profile),
        ) {
            (Some((config, jumphost)), Ok(mut options)) => {
                options.jumphost = jumphost;
                self.set_form_feedback(Some(true), Some(i18n.t("ssh.form.checking_host_key")), cx);
                Some(PreparedEtConnect {
                    config,
                    title: profile.name,
                    options,
                })
            }
            (None, _) => {
                self.set_form_feedback(
                    Some(false),
                    Some(i18n.t("et.form.missing_credentials")),
                    cx,
                );
                None
            }
            (_, Err(_)) => {
                self.set_form_feedback(Some(false), Some(i18n.t("et.form.invalid_tunnel")), cx);
                None
            }
        };
        Some(ProfileSubmission {
            open,
            persisted: true,
        })
    }
}

struct EtDraftSettings {
    title: String,
    host: String,
    ssh_port: u16,
    username: String,
    et_port: u16,
    server_executable: String,
    disconnect_timeout_secs: Option<u32>,
    jump_ports: Option<(u16, u16)>,
    tunnels: Vec<SavedEtTunnel>,
    reverse_tunnels: Vec<SavedEtTunnel>,
}

impl EtDraftSettings {
    fn read(form: &NewConnectionForm) -> Result<Self, &'static str> {
        let host = form.host.trim().to_owned();
        let username = form.username.trim().to_owned();
        if host.is_empty() || username.is_empty() {
            return Err("ssh.form.validation_required");
        }
        let ssh_port = et_form_port(&form.port).ok_or("ssh.form.validation_required")?;
        match form.auth_tab {
            SshAuthTab::SshKey if form.key_path.trim().is_empty() => {
                return Err("ssh.form.key_path_required");
            }
            SshAuthTab::ManagedKey if form.managed_key_id.trim().is_empty() => {
                return Err("ssh.form.managed_key_required");
            }
            SshAuthTab::Certificate
                if form.key_path.trim().is_empty() || form.cert_path.trim().is_empty() =>
            {
                return Err("ssh.form.certificate_paths_required");
            }
            _ => {}
        }
        let executable = trimmed_option(&form.et_server_executable)
            .ok_or("et.form.server_executable_required")?;
        Ok(Self {
            title: trimmed_option(&form.name).unwrap_or_else(|| format!("{username}@{host}")),
            host,
            ssh_port,
            username,
            et_port: et_form_port(&form.et_port).ok_or("et.form.invalid_et_port")?,
            server_executable: executable,
            disconnect_timeout_secs: et_form_disconnect_timeout(&form.et_disconnect_timeout_secs)?,
            jump_ports: et_form_jumphost_ports(form)?,
            tunnels: parse_et_tunnels(&form.et_tunnels, false)
                .map_err(|_| "et.form.invalid_tunnel")?,
            reverse_tunnels: parse_et_tunnels(&form.et_reverse_tunnels, true)
                .map_err(|_| "et.form.invalid_tunnel")?,
        })
    }

    fn connect(
        self,
        form: &mut NewConnectionForm,
        store: &ConnectionStore,
        i18n: &I18n,
    ) -> Result<PreparedEtConnect, String> {
        let previous = form
            .et_profile_id
            .as_deref()
            .and_then(|id| store.get_et_profile(id));
        let mut proxy_auth = saved_proxy_hop_auth_from_store(
            store,
            form,
            &i18n.t("sessions.saved_next_hop.missing_credentials"),
        )?;
        if let Some(previous) = previous {
            for (hop, auth) in form
                .proxy_hops
                .iter()
                .filter(|h| h.complete())
                .zip(&mut proxy_auth)
            {
                if auth.is_some() || hop.has_explicit_secret_draft() {
                    continue;
                }
                if let Some(saved) = hop
                    .persisted_proxy_hop_index
                    .and_then(|i| previous.proxy_chain.get(i))
                    .filter(|saved| {
                        saved.host == hop.host.trim()
                            && Some(saved.port) == et_form_port(&hop.port)
                            && saved.username == hop.username.trim()
                            && ssh_auth_tab_from_saved_auth(&saved.auth) == hop.auth_tab
                            && saved.auth.key_path().unwrap_or_default() == hop.key_path.trim()
                            && saved.auth.managed_key_id().unwrap_or_default()
                                == hop.managed_key_id.trim()
                            && saved.auth.cert_path().unwrap_or_default() == hop.cert_path.trim()
                            && saved.auth.uses_empty_password() == hop.empty_password
                    })
                {
                    *auth = runtime_et_saved_auth(store, &saved.auth, None);
                }
            }
        }
        let primary_secret = previous
            .filter(|profile| {
                profile.host == self.host
                    && profile.ssh_port == self.ssh_port
                    && profile.username == self.username
                    && ssh_auth_tab_from_saved_auth(&profile.auth) == form.auth_tab
                    && profile.auth.key_path().unwrap_or_default() == form.key_path.trim()
                    && profile.auth.managed_key_id().unwrap_or_default()
                        == form.managed_key_id.trim()
                    && profile.auth.cert_path().unwrap_or_default() == form.cert_path.trim()
            })
            .and_then(|profile| match form.auth_tab {
                SshAuthTab::Password
                    if form.password.is_empty()
                        && !form.empty_password
                        && !profile.auth.uses_empty_password() =>
                {
                    store.get_saved_auth_password(&profile.auth).ok()
                }
                SshAuthTab::DefaultKey
                | SshAuthTab::SshKey
                | SshAuthTab::ManagedKey
                | SshAuthTab::Certificate
                    if form.passphrase.is_empty() =>
                {
                    store
                        .get_saved_auth_passphrase(&profile.auth)
                        .ok()
                        .flatten()
                }
                _ => None,
            });
        let jumphost = if let Some(ports) = self.jump_ports {
            let previous = previous.and_then(|p| same_jump(p.jumphost.as_ref(), form, ports.0));
            let mut jump = jumphost_from_form(form, ports, previous);
            let explicit_secret = match &mut jump.auth {
                SavedAuth::Password {
                    plaintext_password, ..
                } => plaintext_password.take(),
                SavedAuth::Key {
                    plaintext_passphrase,
                    ..
                } => plaintext_passphrase.take(),
                _ => None,
            };
            let auth = if explicit_secret.is_none()
                && matches!(
                    jump.auth.conventional_fallback(),
                    SavedAuth::Password {
                        empty_password: false,
                        keychain_id: None,
                        ..
                    }
                ) {
                AuthMethod::password_prompt()
            } else {
                runtime_et_saved_auth(store, &jump.auth, explicit_secret)
                    .ok_or_else(|| i18n.t("et.form.missing_credentials"))?
            };
            Some(et_jumphost_options(&jump, auth))
        } else {
            None
        };
        let options = EtConnectionOptions {
            origin: form.terminal_origin,
            saved_profile_id: form.et_profile_id.clone(),
            et_port: self.et_port,
            et_host_override: trimmed_option(&form.et_host_override),
            server_executable: self.server_executable,
            server_fifo: trimmed_option(&form.et_server_fifo),
            ip_family: form.et_ip_family,
            disconnect_timeout_secs: self.disconnect_timeout_secs,
            jumphost,
            tunnels: self.tunnels.iter().map(runtime_et_tunnel).collect(),
            reverse_tunnels: self.reverse_tunnels.iter().map(runtime_et_tunnel).collect(),
            post_connect_command: trimmed_option(&form.post_connect_command),
            default_project_directory: form.normalized_project_directory(),
            terminal: form.terminal.clone(),
            public_mcp_open_token: None,
            runtime_connection_attempt_id: None,
        };
        let config = SshConfig {
            host: self.host,
            port: self.ssh_port,
            username: self.username,
            auth: runtime_et_auth_with_saved_secret(form, primary_secret),
            proxy_chain: proxy_chain_from_form(store, form, RuntimeSecretHandoff::Move, proxy_auth),
            identity_agent: identity_agent_from_form(&form.identity_agent),
            legacy_ssh_compatibility: form.legacy_ssh_compatibility,
            ssh_algorithms: form.ssh_algorithms.clone(),
            strict_host_key_checking: true,
            pre_connect_command: trimmed_option(&form.pre_connect_command),
            ..SshConfig::default()
        };
        Ok(PreparedEtConnect {
            config,
            title: self.title,
            options,
        })
    }

    fn save_request(
        mut self,
        form: &mut NewConnectionForm,
        previous: Option<&oxideterm_connections::SavedEtProfile>,
        proxy_chain: Vec<SavedProxyHop>,
        i18n: &I18n,
    ) -> SaveEtProfileRequest {
        if let Some(previous) = previous {
            preserve_tunnel_ids(&mut self.tunnels, &previous.tunnels);
            preserve_tunnel_ids(&mut self.reverse_tunnels, &previous.reverse_tunnels);
        }
        let jumphost = self.jump_ports.map(|ports| {
            let previous = same_jump(previous.and_then(|p| p.jumphost.as_ref()), form, ports.0);
            jumphost_from_form(form, ports, previous)
        });
        SaveEtProfileRequest {
            id: form.et_profile_id.clone(),
            name: self.title,
            group: serial_profile_group_from_form(&form.group, i18n),
            notes: saved_profile_notes(&form.notes),
            icon: asset_icon_from_form(&form.icon),
            color: asset_color_from_form(&form.color),
            icon_background_color: asset_color_from_form(&form.icon_background_color),
            host: self.host,
            ssh_port: self.ssh_port,
            username: self.username,
            auth: saved_et_auth_from_form(form),
            proxy_chain,
            et_port: self.et_port,
            et_host_override: trimmed_option(&form.et_host_override),
            server_executable: self.server_executable,
            server_fifo: trimmed_option(&form.et_server_fifo),
            ip_family: form.et_ip_family,
            disconnect_timeout_secs: self.disconnect_timeout_secs,
            jumphost,
            tunnels: self.tunnels,
            reverse_tunnels: self.reverse_tunnels,
            identity_agent: identity_agent_from_form(&form.identity_agent),
            legacy_ssh_compatibility: form.legacy_ssh_compatibility,
            ssh_algorithms: form.ssh_algorithms.clone(),
            terminal: form.terminal.clone(),
            pre_connect_command: trimmed_option(&form.pre_connect_command),
            post_connect_command: trimmed_option(&form.post_connect_command),
            default_project_directory: form.normalized_project_directory(),
        }
    }
}

fn trimmed_option(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn same_jump<'a>(
    previous: Option<&'a SavedEtJumphost>,
    form: &NewConnectionForm,
    ssh_port: u16,
) -> Option<&'a SavedEtJumphost> {
    previous.filter(|jump| {
        jump.host == form.et_jumphost_host.trim()
            && jump.ssh_port == ssh_port
            && jump.username == form.et_jumphost_username.trim()
    })
}

fn jumphost_from_form(
    form: &mut NewConnectionForm,
    (ssh_port, et_port): (u16, u16),
    previous: Option<&SavedEtJumphost>,
) -> SavedEtJumphost {
    let auth = match form.et_jumphost_auth_tab {
        SshAuthTab::Password => SavedAuth::Password {
            empty_password: previous.is_some_and(|jump| jump.auth.uses_empty_password())
                && form.et_jumphost_password.is_empty(),
            keychain_id: previous.and(form.et_jumphost_saved_password_keychain_id.clone()),
            plaintext_password: (!form.et_jumphost_password.is_empty())
                .then(|| SecretString::from(std::mem::take(&mut form.et_jumphost_password))),
        },
        SshAuthTab::DefaultKey | SshAuthTab::SshKey => {
            let key_path = form.et_jumphost_key_path.trim().to_owned();
            match previous.filter(|jump| {
                jump.auth.key_path() == Some(key_path.as_str())
                    && form.et_jumphost_key_passphrase.is_empty()
            }) {
                Some(jump) => jump.auth.clone(),
                None => SavedAuth::Key {
                    key_path,
                    has_passphrase: !form.et_jumphost_key_passphrase.is_empty(),
                    passphrase_keychain_id: None,
                    plaintext_passphrase: (!form.et_jumphost_key_passphrase.is_empty()).then(
                        || SecretString::from(std::mem::take(&mut form.et_jumphost_key_passphrase)),
                    ),
                },
            }
        }
        SshAuthTab::Agent => SavedAuth::Agent,
        tab => previous
            .filter(|jump| ssh_auth_tab_from_saved_auth(&jump.auth) == tab)
            .map_or(SavedAuth::Agent, |jump| jump.auth.clone()),
    };
    SavedEtJumphost {
        host: form.et_jumphost_host.trim().to_owned(),
        ssh_port,
        et_port,
        username: form.et_jumphost_username.trim().to_owned(),
        auth,
        server_executable: form.et_jumphost_server_executable.trim().to_owned(),
        server_fifo: trimmed_option(&form.et_jumphost_server_fifo),
    }
}

fn preserve_tunnel_ids(tunnels: &mut [SavedEtTunnel], previous: &[SavedEtTunnel]) {
    let mut previous: Vec<_> = previous.iter().map(Some).collect();
    for tunnel in tunnels {
        let rule = runtime_et_tunnel(tunnel);
        if let Some(slot) = previous
            .iter_mut()
            .find(|old| old.is_some_and(|old| runtime_et_tunnel(old) == rule))
            && let Some(old) = slot.take()
        {
            // Preserve the original saved representation as well as its ID.
            *tunnel = old.clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxideterm_connections::SavedEtTunnelEndpoint::Tcp;

    #[test]
    fn disabling_saved_et_empty_password_prompts_on_connect() {
        let profile = oxideterm_connections::SavedEtProfile::new(
            "ET",
            "shell.test",
            22,
            "user",
            SavedAuth::Password {
                empty_password: true,
                keychain_id: None,
                plaintext_password: None,
            },
        );
        let mut form = form_from_et_profile(&profile, String::new());
        form.empty_password = false;
        let data = oxideterm_connections::ConnectionStoreData {
            et_profiles: vec![profile],
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        std::fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();
        let store = ConnectionStore::load_read_only(path).unwrap();
        let open = EtDraftSettings::read(&form)
            .unwrap()
            .connect(&mut form, &store, &I18n::default())
            .unwrap();

        assert!(matches!(
            open.config.auth,
            AuthMethod::Password { prompt: true, .. }
        ));
    }

    #[test]
    fn saved_tunnel_ids_follow_rules_when_the_editor_reorders_them() {
        let previous = [
            SavedEtTunnel {
                id: "first".into(),
                source: Tcp {
                    host: None,
                    port: 8080,
                },
                destination: Tcp {
                    host: None,
                    port: 80,
                },
                environment_variable: None,
            },
            SavedEtTunnel {
                id: "second".into(),
                source: Tcp {
                    host: Some("::1".into()),
                    port: 9000,
                },
                destination: Tcp {
                    host: None,
                    port: 90,
                },
                environment_variable: None,
            },
        ];
        let mut edited = parse_et_tunnels("[::1]:9000 -> localhost:90\n8080:80", false).unwrap();
        preserve_tunnel_ids(&mut edited, &previous);

        assert_eq!(edited, [previous[1].clone(), previous[0].clone()]);
    }
}
