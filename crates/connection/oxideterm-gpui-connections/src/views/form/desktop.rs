use super::*;
use gpui::PathPromptOptions;

impl ConnectionFlowEntity {
    pub fn choose_private_key(flow: &Entity<Self>, i18n: &I18n, cx: &mut App) {
        pick_path(flow, NewConnectionField::KeyPath, i18n, cx);
    }
}

pub(super) fn pick_path(
    flow: &Entity<ConnectionFlowEntity>,
    field: NewConnectionField,
    i18n: &I18n,
    cx: &mut App,
) {
    let receiver = cx.prompt_for_paths(PathPromptOptions {
        files: true,
        directories: false,
        multiple: false,
        prompt: Some(SharedString::from(
            i18n.t("sessionManager.edit_properties.browse"),
        )),
    });
    let selection = async move {
        match receiver.await {
            Ok(Ok(Some(paths))) => Ok(paths
                .into_iter()
                .next()
                .map(|path| path.to_string_lossy().to_string())),
            Ok(Ok(None)) | Err(_) => Ok(None),
            Ok(Err(error)) => {
                tracing::warn!(%error, ?field, "connection file picker failed");
                Err(error.to_string())
            }
        }
    };
    flow.update(cx, |connection_flow, cx| {
        connection_flow.start_path_picker(field, selection, cx);
    });
}
impl ConnectionFormView {
    fn set_picker_error(
        &mut self,
        presence: oxideterm_gpui_ui::motion::ExitPresence,
        message: String,
        cx: &mut Context<Self>,
    ) {
        self.update_connection_form_state(cx, |state| {
            if state.presence == presence
                && let Some(form) = state.form.as_mut()
            {
                form.error = Some(message);
            }
        });
        cx.notify();
    }

    pub(super) fn pick_rdp_shared_folder(&mut self, cx: &mut Context<Self>) {
        let presence = self.connection_form_state(cx).presence;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(self.i18n.t("modals.new_connection.rdp_share_folder").into()),
        });
        cx.spawn(async move |this, cx| {
            let paths = match picker.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    tracing::warn!(%error, "rdp shared folder picker failed");
                    let message = error.to_string();
                    let _ = this.update(cx, |this, cx| {
                        this.set_picker_error(presence, message, cx);
                    });
                    return;
                }
            };
            let _ = this.update(cx, |this, cx| {
                this.update_connection_form_state(cx, |state| {
                    if state.presence == presence
                        && let Some(form) = state.form.as_mut()
                        && matches!(
                            form.transport,
                            NewConnectionTransport::Rdp | NewConnectionTransport::Spice
                        )
                    {
                        form.rdp_shared_folder = paths.into_iter().next();
                    }
                });
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn import_rdp_file(&mut self, cx: &mut Context<Self>) {
        let presence = self.connection_form_state(cx).presence;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.i18n.t("modals.new_connection.rdp_import").into()),
        });
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let paths = match picker.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    tracing::warn!(%error, "rdp import file picker failed");
                    let message = error.to_string();
                    let _ = this.update(cx, |this, cx| {
                        this.set_picker_error(presence, message, cx);
                    });
                    return;
                }
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let result = runtime
                .spawn_blocking(move || oxideterm_remote_desktop::RdpFile::read(&path))
                .await;
            let _ = this.update(cx, |this, cx| {
                let invalid = this.i18n.t("modals.new_connection.rdp_file_error");
                this.update_connection_form_state(cx, |state| {
                    if state.presence != presence
                        || state.mode() != crate::form_state::NewConnectionFormMode::NewConnection
                    {
                        return;
                    }
                    let Some(form) = state.form.as_mut().filter(|f| {
                        f.transport == NewConnectionTransport::Rdp
                            && f.remote_desktop_profile_id.is_none()
                    }) else {
                        return;
                    };
                    match result {
                        Ok(Ok(entry)) => {
                            // A newly imported target must not inherit a password or local device grants.
                            let mut draft = NewConnectionForm::default();
                            draft.transport = NewConnectionTransport::Rdp;
                            draft.host = entry.host;
                            draft.port = entry.port.to_string();
                            draft.username = entry.username;
                            draft.rdp_domain = entry.domain;
                            draft
                                .remote_desktop_session_options
                                .display
                                .use_all_monitors = entry.multimon;
                            draft.remote_desktop_session_options.rdp.alternate_shell =
                                entry.alternate_shell;
                            draft.remote_desktop_session_options.rdp.work_dir = entry.work_dir;
                            if !draft
                                .remote_desktop_session_options
                                .rdp
                                .alternate_shell
                                .is_empty()
                            {
                                draft.active_drawer =
                                    Some(crate::form_state::ConnectionFormDrawer::RemoteFeatures);
                            }
                            draft.focused_field = NewConnectionField::Username;
                            state.replace_with_new_form(draft);
                        }
                        _ => form.error = Some(invalid),
                    }
                });
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn import_spice_vv_file(&mut self, cx: &mut Context<Self>) {
        let presence = self.connection_form_state(cx).presence;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.i18n.t("modals.new_connection.spice_import_vv").into()),
        });
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let paths = match picker.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    tracing::warn!(%error, "spice vv file picker failed");
                    let message = error.to_string();
                    let _ = this.update(cx, |this, cx| {
                        this.set_picker_error(presence, message, cx);
                    });
                    return;
                }
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let result = runtime
                .spawn_blocking(move || oxideterm_remote_desktop::SpiceVvFile::read(&path))
                .await;
            let _ = this.update(cx, |this, cx| {
                let invalid = this.i18n.t("modals.new_connection.spice_vv_file_error");
                this.update_connection_form_state(cx, |state| {
                    if state.presence != presence
                        || state.mode() != crate::form_state::NewConnectionFormMode::NewConnection
                    {
                        return;
                    }
                    let Some(form) = state.form.as_mut().filter(|f| {
                        f.transport == NewConnectionTransport::Spice
                            && f.remote_desktop_profile_id.is_none()
                    }) else {
                        return;
                    };
                    match result {
                        Ok(Ok(entry)) => {
                            let mut draft = NewConnectionForm::default();
                            draft.transport = NewConnectionTransport::Spice;
                            draft.name = entry.title.clone();
                            draft.host = entry.host.clone();
                            draft.port = entry.primary_port().to_string();
                            draft.spice_tls_port_text = entry
                                .tls_port
                                .map(|port| port.to_string())
                                .unwrap_or_default();
                            if let Some(secret) = entry.password.as_ref() {
                                draft.password = secret.expose_secret().to_string();
                                draft.save_password = false;
                            }
                            draft
                                .remote_desktop_session_options
                                .display
                                .use_all_monitors = entry.fullscreen;
                            let spice = &mut draft.remote_desktop_session_options.spice;
                            spice.tls_port = entry.tls_port;
                            spice.host_subject = entry.host_subject;
                            spice.ca_cert_pem = entry.ca_cert_pem;
                            spice.tls_ciphers = entry.tls_ciphers;
                            spice.proxy = entry.proxy;
                            spice.usb_redirection = entry.enable_usbredir;
                            spice.smartcard = entry.enable_smartcard;
                            draft.focused_field = NewConnectionField::Password;
                            state.replace_with_new_form(draft);
                        }
                        _ => form.error = Some(invalid),
                    }
                });
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn pick_spice_ca_cert(&mut self, cx: &mut Context<Self>) {
        let presence = self.connection_form_state(cx).presence;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(self.i18n.t("modals.new_connection.spice_load_ca").into()),
        });
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let paths = match picker.await {
                Ok(Ok(Some(paths))) => paths,
                Ok(Ok(None)) | Err(_) => return,
                Ok(Err(error)) => {
                    tracing::warn!(%error, "spice ca certificate picker failed");
                    let message = error.to_string();
                    let _ = this.update(cx, |this, cx| {
                        this.set_picker_error(presence, message, cx);
                    });
                    return;
                }
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let result = runtime
                .spawn_blocking(move || -> std::io::Result<String> {
                    let meta = std::fs::metadata(&path)?;
                    if !meta.is_file() || meta.len() > 64 * 1024 {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            "CA certificate file exceeds size limit",
                        ));
                    }
                    let text = std::fs::read_to_string(&path)?;
                    if !text.contains("-----BEGIN ") {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::InvalidData,
                            "CA certificate file is not PEM encoded",
                        ));
                    }
                    Ok(text)
                })
                .await;
            let _ = this.update(cx, |this, cx| {
                let invalid = this.i18n.t("modals.new_connection.spice_ca_file_error");
                this.update_connection_form_state(cx, |state| {
                    if state.presence != presence {
                        return;
                    }
                    if let Some(form) = state
                        .form
                        .as_mut()
                        .filter(|f| f.transport == NewConnectionTransport::Spice)
                    {
                        match result {
                            Ok(Ok(pem)) => {
                                form.remote_desktop_session_options.spice.ca_cert_pem = pem;
                                form.error = None;
                            }
                            _ => form.error = Some(invalid),
                        }
                    }
                });
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn export_rdp_file(&mut self, cx: &mut Context<Self>) {
        let state = self.connection_form_state(cx);
        let Some(form) = state.form.as_ref() else {
            return;
        };
        let presence = state.presence;
        let entry = oxideterm_remote_desktop::RdpFile {
            host: form.host.trim().into(),
            port: form.port.trim().parse().unwrap_or(0),
            username: form.username.clone(),
            domain: form.rdp_domain.clone(),
            alternate_shell: form
                .remote_desktop_session_options
                .rdp
                .alternate_shell
                .clone(),
            work_dir: form.remote_desktop_session_options.rdp.work_dir.clone(),
            multimon: form.remote_desktop_session_options.display.use_all_monitors,
        };
        if entry.host.is_empty()
            || entry.port == 0
            || form.remote_desktop_ssh_gateway_connection_id.is_some()
            || form.upstream_proxy_policy == NewConnectionUpstreamProxyPolicy::Custom
            || (form.upstream_proxy_policy == NewConnectionUpstreamProxyPolicy::UseGlobal
                && self.environment.global_upstream_proxy_configured)
        {
            let message = self.i18n.t("modals.new_connection.rdp_file_error");
            self.update_connection_form_state(cx, |s| {
                if let Some(f) = s.form.as_mut() {
                    f.error = Some(message);
                }
            });
            cx.notify();
            return;
        }
        let picker = cx.prompt_for_new_path(std::path::Path::new("."), Some("desktop.rdp"));
        let Some(runtime) = self.runtime.clone() else {
            return;
        };
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picker.await else {
                return;
            };
            if !matches!(
                runtime.spawn_blocking(move || entry.save(&path)).await,
                Ok(Ok(()))
            ) {
                let _ = this.update(cx, |this, cx| {
                    let message = this.i18n.t("modals.new_connection.rdp_file_error");
                    this.update_connection_form_state(cx, |s| {
                        if s.presence == presence
                            && let Some(f) = s.form.as_mut()
                        {
                            f.error = Some(message);
                        }
                    });
                    cx.notify();
                });
            }
        })
        .detach();
    }
}

pub(super) fn serial_ports() -> Result<Vec<crate::form_model::SerialPortInfo>, String> {
    oxideterm_terminal::serial_list_ports().map_err(|error| error.to_string())
}

use crate::form_model::SshAlgorithmPreferences;
impl FormAlgorithmCapabilities {
    pub(in crate::views) fn desktop() -> Self {
        fn choices(offer: oxideterm_ssh::SshAlgorithmOffer) -> SshAlgorithmPreferences {
            SshAlgorithmPreferences {
                kex: offer.kex,
                host_key: offer.host_key_algorithms,
                cipher: offer.ciphers,
                mac: offer.macs,
                compression: offer.compression,
            }
        }
        let report = oxideterm_ssh::ssh_capability_report();
        Self {
            default_offer: choices(report.default_offer),
            legacy_compatibility_offer: choices(report.legacy_compatibility_offer),
            post_quantum_offer: choices(report.post_quantum_offer),
            guomi_offer: choices(report.guomi_offer),
            guomi_preset: oxideterm_ssh::guomi_algorithm_preferences(),
        }
    }
}
