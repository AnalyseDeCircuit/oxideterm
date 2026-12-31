// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::*;
use crate::views::ConnectionsViews;
use gpui::App;
use oxideterm_ssh::NodeId;

pub struct ConnectionSubmission {
    pub persisted: bool,
    pub warning: Option<String>,
    pub effect: Option<ConnectionSubmissionEffect>,
}

/// Only effects that need the workspace's stores, live sessions, or window.
pub enum ConnectionSubmissionEffect {
    Ftp,
    LocalTerminal(LocalFormSubmission),
    Sqlite(SqliteFormSubmission),
    Console(ConsoleFormOpen),
    Ble(BleOpenRequest),
    Container(crate::submission::ContainerOpenRequest),
    Mosh(Box<PreparedMoshConnect>, Option<String>),
    Et(Box<PreparedEtConnect>, Option<String>),
    Desktop(DesktopFormOpen),
    WslGraphics,
    SavedAuthentication(SavedPromptLaunch),
    SavedEdit { id: String, next: AfterSshEdit },
    Duplicate { status: String },
    Preflight(SshFormOpen),
    CloseForm,
    ConfirmBatch { generation: u64, details: String },
    ReportSaveError(String),
}

pub enum AfterSshEdit {
    FocusPane {
        status: String,
    },
    Prompt {
        message: String,
    },
    Reconnect {
        node: NodeId,
        config: SshConfig,
        title: String,
        open_sftp: bool,
    },
}

pub enum ConsoleFormOpen {
    Serial(SerialFormOpen),
    Telnet(TelnetFormOpen),
}

pub enum ConsoleProfileAfterOpen {
    Serial(Option<SaveSerialProfileRequest>),
    Telnet(Option<SaveTelnetProfileRequest>, Option<String>),
}

impl<T> ProfileSubmission<T> {
    fn into_effect(
        self,
        make_effect: impl FnOnce(T) -> ConnectionSubmissionEffect,
    ) -> ConnectionSubmission {
        ConnectionSubmission {
            persisted: self.persisted,
            warning: None,
            effect: self.open.map(make_effect),
        }
    }
}

fn effect(effect: ConnectionSubmissionEffect) -> ConnectionSubmission {
    ConnectionSubmission {
        persisted: false,
        warning: None,
        effect: Some(effect),
    }
}

pub struct SqliteFormSubmission {
    request: oxideterm_connections::SaveSqliteProfileRequest,
    save: bool,
    pub launch: bool,
}

impl SqliteFormSubmission {
    pub fn profile_id(&self) -> Option<&str> {
        self.request.id.as_deref()
    }

    pub fn path(&self) -> &str {
        &self.request.path
    }

    pub fn read_only(&self) -> bool {
        self.request.read_only
    }

    pub fn display_name(&self) -> String {
        if !self.request.name.is_empty() {
            return self.request.name.clone();
        }
        std::path::Path::new(&self.request.path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("SQLite")
            .to_string()
    }
}

pub struct LocalFormSubmission {
    request: oxideterm_connections::SaveLocalTerminalProfileRequest,
    save: bool,
    pub launch: bool,
}

impl LocalFormSubmission {
    pub fn profile_id(&self) -> Option<&str> {
        self.request.id.as_deref()
    }

    pub fn shell_id(&self) -> Option<&str> {
        self.request.shell_id.as_deref()
    }

    pub fn executable(&self) -> Option<&str> {
        self.request.executable.as_deref()
    }

    pub fn args(&self) -> &[String] {
        &self.request.args
    }

    pub fn cwd(&self) -> Option<&str> {
        self.request.cwd.as_deref()
    }

    pub fn pre_connect_command(&self) -> Option<&str> {
        self.request.pre_connect_command.as_deref()
    }

    pub fn terminal(&self) -> &oxideterm_connections::ConnectionTerminalOptions {
        &self.request.terminal
    }

    pub fn title(
        &self,
        shell_label: Option<&str>,
        default_title: impl FnOnce() -> String,
    ) -> String {
        if self.request.name.is_empty() {
            shell_label.map(str::to_owned).unwrap_or_else(default_title)
        } else {
            self.request.name.clone()
        }
    }
}

impl ConnectionFlowEntity {
    fn prepare_sqlite_form(
        &mut self,
        action: NewConnectionSubmitAction,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> Option<SqliteFormSubmission> {
        let form = self.form.form.as_ref()?;
        let save = action != NewConnectionSubmitAction::Connect;
        let path = form.sqlite_path.trim();
        if path.is_empty() {
            self.set_local_form_error(i18n.t("sqlite.form.path_required"), cx);
            return None;
        }
        #[cfg(not(target_family = "wasm"))]
        {
            // Both modes open existing files. Only the create picker creates a database.
            let mode = oxideterm_sqlite::SqliteOpenMode::ReadOnly;
            if let Err(err) =
                oxideterm_sqlite::validate_sqlite_file_path(std::path::Path::new(path), mode)
            {
                let key = match err {
                    oxideterm_sqlite::SqlitePathValidationError::IsDirectory => {
                        "sqlite.form.path_is_directory"
                    }
                    oxideterm_sqlite::SqlitePathValidationError::NotFound => {
                        "sqlite.form.path_not_found"
                    }
                    oxideterm_sqlite::SqlitePathValidationError::NotSqliteFile => {
                        "sqlite.form.invalid_sqlite_file"
                    }
                };
                self.set_local_form_error(i18n.t(key), cx);
                return None;
            }
        }
        let fallback_name = std::path::Path::new(path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("SQLite")
            .to_string();
        let name = if form.name.trim().is_empty() {
            fallback_name
        } else {
            form.name.trim().to_owned()
        };
        Some(SqliteFormSubmission {
            request: oxideterm_connections::SaveSqliteProfileRequest {
                id: form.sqlite_profile_id.clone(),
                name,
                group: (!connection_group_is_ungrouped(&form.group, i18n))
                    .then(|| form.group.trim().to_owned()),
                path: path.to_owned(),
                read_only: form.sqlite_read_only,
                icon: (!form.icon.is_empty()).then(|| form.icon.clone()),
                color: (!form.color.is_empty()).then(|| form.color.clone()),
                icon_background_color: (!form.icon_background_color.is_empty())
                    .then(|| form.icon_background_color.clone()),
                notes: (!form.notes.trim().is_empty()).then(|| form.notes.trim().to_owned()),
                tags: form.tags.clone(),
            },
            save,
            launch: action != NewConnectionSubmitAction::Save,
        })
    }

    pub fn persist_sqlite_form(
        &mut self,
        plan: SqliteFormSubmission,
        store: &mut ConnectionStore,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Option<String>> {
        if !plan.save {
            return Ok(None);
        }
        let profile = store.upsert_sqlite_profile(plan.request)?;
        if let Some(form) = self.form.form.as_mut() {
            form.sqlite_profile_id = Some(profile.id.clone());
            cx.notify();
        }
        Ok(Some(profile.id))
    }

    fn prepare_local_form(
        &mut self,
        action: NewConnectionSubmitAction,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> Option<LocalFormSubmission> {
        let form = self.form.form.as_ref()?;
        let save = action != NewConnectionSubmitAction::Connect;
        let name = form.name.trim();
        if save && name.is_empty() {
            self.set_local_form_error(i18n.t("local_session.name_required"), cx);
            return None;
        }
        Some(LocalFormSubmission {
            request: oxideterm_connections::SaveLocalTerminalProfileRequest {
                id: form.local_profile_id.clone(),
                name: name.to_owned(),
                icon: (!form.icon.is_empty()).then(|| form.icon.clone()),
                color: (!form.color.is_empty()).then(|| form.color.clone()),
                icon_background_color: (!form.icon_background_color.is_empty())
                    .then(|| form.icon_background_color.clone()),
                shell_id: form.local_shell_id.clone(),
                executable: (!form.local_executable.trim().is_empty())
                    .then(|| form.local_executable.trim().to_owned()),
                args: oxideterm_connections::parse_local_terminal_args(&form.local_args),
                cwd: (!form.local_cwd.trim().is_empty()).then(|| form.local_cwd.trim().to_owned()),
                pre_connect_command: (!form.pre_connect_command.trim().is_empty())
                    .then(|| form.pre_connect_command.trim().to_string()),
                terminal: form.terminal.clone(),
                group: (!connection_group_is_ungrouped(&form.group, i18n))
                    .then(|| form.group.trim().to_owned()),
            },
            save,
            launch: action != NewConnectionSubmitAction::Save,
        })
    }

    pub fn persist_local_form(
        &mut self,
        plan: LocalFormSubmission,
        store: &mut ConnectionStore,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<Option<String>> {
        if !plan.save {
            return Ok(None);
        }
        let profile = store.upsert_local_terminal_profile(plan.request)?;
        if let Some(form) = self.form.form.as_mut() {
            form.local_profile_id = Some(profile.id.clone());
            cx.notify();
        }
        Ok(Some(profile.id))
    }

    pub fn set_local_form_error(&mut self, message: String, cx: &mut Context<Self>) {
        if let Some(form) = self.form.form.as_mut() {
            form.error = Some(message);
            cx.notify();
        }
    }

    pub fn set_form_group(&mut self, group: String, cx: &mut Context<Self>) {
        if let Some(form) = self.form.form.as_mut() {
            form.group = group;
            cx.notify();
        }
    }

    pub fn open_desktop_reconnect_form(
        &mut self,
        mut form: NewConnectionForm,
        reconnect_id: Option<String>,
        cx: &mut Context<Self>,
    ) {
        form.standalone_connection_id = reconnect_id;
        self.replace_form(form, cx);
    }

    pub fn open_duplicate_form(
        &mut self,
        form: NewConnectionForm,
        source_id: &str,
        cx: &mut Context<Self>,
    ) {
        self.form.replace_with_new_form(form);
        self.form.duplicating_saved_connection_id = Some(source_id.to_owned());
        cx.notify();
    }

    pub fn submit_form<'a>(
        &mut self,
        action: NewConnectionSubmitAction,
        store: &mut ConnectionStore,
        settings: &PersistedSettings,
        i18n: &I18n,
        router: &oxideterm_ssh::NodeRouter,
        reconnect_profile: impl FnOnce(&str) -> Option<&'a RemoteDesktopProfile>,
        cx: &mut Context<Self>,
    ) -> Option<ConnectionSubmission> {
        if self.form.form.as_ref()?.batch_edit.is_some() {
            return self.submit_batch(store, settings, i18n, cx);
        }
        use ConnectionSubmissionEffect::*;
        if let Some(expected) = self.form.form.as_ref().and_then(|form| form.saved_identity)
            && let Some(id) = &self.form.editing_saved_connection_id
            && (store.refresh_if_changed().is_err()
                || store.saved_ssh_identity(id) != Some(expected))
        {
            self.set_form_feedback(
                None,
                Some(i18n.t("modals.new_connection.saved_identity_changed")),
                cx,
            );
            return None;
        }
        Some(match self.plan_submission(action, i18n, cx)? {
            FormSubmission::Ftp => effect(Ftp),
            FormSubmission::LocalTerminal => {
                effect(LocalTerminal(self.prepare_local_form(action, i18n, cx)?))
            }
            FormSubmission::Sqlite => effect(Sqlite(self.prepare_sqlite_form(action, i18n, cx)?)),
            FormSubmission::Serial => self
                .submit_serial(store, i18n, action, cx)?
                .into_effect(|open| Console(ConsoleFormOpen::Serial(open))),
            FormSubmission::Telnet => self
                .submit_telnet(store, i18n, action, cx)?
                .into_effect(|open| Console(ConsoleFormOpen::Telnet(open))),
            FormSubmission::Ble => self.submit_ble(store, i18n, action, cx)?.into_effect(Ble),
            FormSubmission::Container => self.submit_container(store, i18n, action, cx)?,
            FormSubmission::Mosh => self
                .submit_mosh(store, i18n, action, cx)?
                .into_effect(|open| Mosh(Box::new(open), self.reconnect_id().map(str::to_owned))),
            FormSubmission::Et => self
                .submit_et(store, i18n, action, cx)?
                .into_effect(|open| Et(Box::new(open), self.reconnect_id().map(str::to_owned))),
            FormSubmission::RemoteDesktop => {
                let restored = self.reconnect_id().and_then(reconnect_profile);
                self.submit_desktop(store, settings, i18n, action, restored, cx)?
                    .into_effect(Desktop)
            }
            FormSubmission::StandaloneSftp if action == NewConnectionSubmitAction::Connect => {
                let path = self.form.form.as_ref()?.sftp_initial_remote_path.trim();
                let intent = SshConnectionIntent::StandaloneSftp {
                    owner: std::sync::Arc::new(Some(self.form.draft_generation)),
                    saved_profile_id: None,
                    initial_remote_path: (!path.is_empty()).then(|| path.to_owned()),
                    pair_launch_token: None,
                };
                effect(Preflight(
                    self.prepare_ssh_launch(store, settings, i18n, intent, cx)?,
                ))
            }
            FormSubmission::StandaloneSftp => self
                .submit_saved_sftp(store, settings, i18n, action, cx)?
                .into_effect(Preflight),
            FormSubmission::WslGraphics => effect(WslGraphics),
            FormSubmission::SavedAuthentication => effect(SavedAuthentication(
                self.submit_saved_prompt(store, settings, i18n, cx)?,
            )),
            FormSubmission::Edit => {
                let edit = self.submit_ssh_edit(store, i18n, false, cx)?;
                let next = match edit.reconnect_node {
                    None => AfterSshEdit::FocusPane {
                        status: i18n.t("sessionManager.edit_properties.save"),
                    },
                    Some(node) => store
                        .get(&edit.id)
                        .and_then(|connection| {
                            let config =
                                oxideterm_session_adapter::ssh_config_from_saved_connection(
                                    store, settings, connection,
                                )?;
                            Some(AfterSshEdit::Reconnect {
                                node,
                                config,
                                title: connection.name.clone(),
                                open_sftp: connection.options.resolves_open_sftp_on_connect(
                                    settings.sftp.auto_open_on_connect,
                                ),
                            })
                        })
                        .unwrap_or_else(|| AfterSshEdit::Prompt {
                            message: i18n.t("sessionManager.edit_properties.password_placeholder"),
                        }),
                };
                ConnectionSubmission {
                    persisted: true,
                    warning: edit.warning,
                    effect: Some(SavedEdit { id: edit.id, next }),
                }
            }
            FormSubmission::Duplicate => {
                self.submit_ssh_edit(store, i18n, true, cx)?;
                ConnectionSubmission {
                    persisted: true,
                    warning: None,
                    effect: Some(Duplicate {
                        status: i18n.t("sessionManager.toast.connection_duplicated"),
                    }),
                }
            }
            FormSubmission::Connect(intent) => effect(Preflight(
                self.prepare_ssh_launch(store, settings, i18n, intent, cx)?,
            )),
            FormSubmission::Save { parent, connect } => {
                let parent_prefix = |node: &NodeId| {
                    crate::conversion::runtime_proxy_hops_for_parent_path(router, node, i18n)
                };
                let prefix = match parent.as_ref() {
                    Some(node) => parent_prefix(node),
                    None => Ok(Vec::new()),
                };
                let mut handoff =
                    self.persist_ssh(store, &router.runtime_store(), prefix, i18n, cx)?;
                let warning = handoff.warning.take();
                let next = if connect {
                    // Read the live route again at launch; the persisted prefix isn't a runtime lease.
                    let route = parent
                        .map(|node| parent_prefix(&node).map(|hops| (node, hops.len())))
                        .transpose();
                    match route.map_err(|error| error.to_string()).and_then(|route| {
                        self.launch_persisted_ssh_form(store, settings, i18n, handoff, route, cx)
                    }) {
                        Ok(open) => Preflight(open),
                        Err(error) => ReportSaveError(error),
                    }
                } else {
                    CloseForm
                };
                ConnectionSubmission {
                    persisted: true,
                    warning,
                    effect: Some(next),
                }
            }
        })
    }

    fn reconnect_id(&self) -> Option<&str> {
        self.form.form.as_ref()?.standalone_connection_id.as_deref()
    }

    pub fn prepare_ssh_launch(
        &mut self,
        store: &ConnectionStore,
        settings: &PersistedSettings,
        i18n: &I18n,
        intent: SshConnectionIntent,
        cx: &mut Context<Self>,
    ) -> Option<SshFormOpen> {
        let (config, title) = self.plan_form_ssh_preflight(store, settings, i18n, &intent, cx)?;
        Some((config, title, intent))
    }

    pub fn enable_prompt_sftp(&mut self, cx: &mut Context<Self>) {
        if let Some(form) = self.form.form.as_mut() {
            form.sftp_on_connect_policy =
                oxideterm_connections::ConnectionSftpOnConnectPolicy::Enabled;
            cx.notify();
        }
    }
}

impl ConnectionsViews {
    pub fn show_catalog_status(&self, status: String, cx: &mut App) {
        self.session_manager
            .update(cx, |manager, cx| manager.set_status(Some(status), cx));
    }

    pub fn report_connection_error(&self, message: String, cx: &mut App) {
        self.report_connection_feedback(false, message, cx);
    }

    pub(crate) fn report_connection_feedback(&self, pending: bool, message: String, cx: &mut App) {
        if !self.flow.update(cx, |flow, cx| {
            flow.set_form_feedback(Some(pending), Some(message.clone()), cx)
        }) {
            self.show_catalog_status(message, cx);
        }
    }

    /// Persist edits made with Connect only after the runtime accepts the terminal.
    pub fn finish_console_open(
        &self,
        result: Result<(), String>,
        save: ConsoleProfileAfterOpen,
        store: &mut ConnectionStore,
        i18n: &I18n,
        cx: &mut App,
    ) -> Option<ProfileSubmission<String>> {
        if let Err(error) = result {
            self.flow.update(cx, |flow, cx| {
                flow.set_form_feedback(Some(false), Some(error), cx)
            });
            return None;
        }
        let (saved, existing_id, error_key) = match save {
            ConsoleProfileAfterOpen::Serial(request) => (
                request.map(|request| {
                    store
                        .upsert_serial_profile(request)
                        .map(|profile| profile.id)
                }),
                None,
                "modals.new_connection.serial_save_failed",
            ),
            ConsoleProfileAfterOpen::Telnet(request, profile_id) => (
                request.map(|request| {
                    store
                        .upsert_telnet_profile(request)
                        .map(|profile| profile.id)
                }),
                profile_id,
                "modals.new_connection.telnet_save_failed",
            ),
        };
        let result = match saved {
            Some(Ok(id)) => ProfileSubmission {
                persisted: true,
                open: Some(id),
            },
            Some(Err(error)) => {
                self.show_catalog_status(format!("{}: {error}", i18n.t(error_key)), cx);
                ProfileSubmission {
                    persisted: false,
                    open: existing_id,
                }
            }
            None => ProfileSubmission {
                persisted: false,
                open: existing_id,
            },
        };
        self.flow.update(cx, |flow, cx| {
            flow.form.clear();
            cx.notify();
        });
        Some(result)
    }
}

impl ConnectionFlowEntity {
    pub fn confirm_batch(&mut self, generation: u64, accept: bool) -> bool {
        if self.form.draft_generation != generation {
            return false;
        }
        let Some(form) = self.form.form.as_mut() else {
            return false;
        };
        let Some(batch) = form.batch_edit.as_mut() else {
            return false;
        };
        form.pending = false;
        batch.confirmed = accept;
        accept
    }

    fn submit_batch(
        &mut self,
        store: &mut ConnectionStore,
        settings: &PersistedSettings,
        i18n: &I18n,
        cx: &mut Context<Self>,
    ) -> Option<ConnectionSubmission> {
        use crate::batch_edit::Fields;
        use crate::session_manager::SessionManagerOpenTarget as Target;
        use oxideterm_connections::ProfileEdit;
        let draft = self.form.form.as_ref()?;
        let keys = draft.batch_changes();
        if draft.pending || keys.is_empty() {
            return None;
        }
        // Single-profile validation can consume secret drafts. Only expose a
        // transient merged form to it, leaving the editable draft intact.
        let mut temporary =
            crate::ConnectionFormState::new(self.form.ble_device_list_focus.clone());
        temporary.staging_profile = true;
        let mut shared = std::mem::replace(&mut self.form, temporary);
        let draft = shared.form.as_ref().expect("active editor");
        let batch = draft.batch_edit.as_ref().expect("batch editor");
        let mut losses = Fields::new();
        let mut message = None;
        let mut warning = None;
        let result = store.edit_profiles(|candidate| {
            let mut changed = false;
            for target in &batch.targets {
                let merged = match batch.merge(candidate, target, draft, &keys, &mut losses, i18n) {
                    Ok(Some(f)) => f,
                    Ok(None) => continue,
                    Err(e) => {
                        message = Some(format!("{} · {e}", batch.name(target, i18n)));
                        return Err(e);
                    }
                };
                self.form.replace_with_new_form(merged);
                if let Target::Connection(id) = target {
                    self.form.editing_saved_connection_id = Some(id.clone());
                    if keys.contains("proxy_hops") && draft.proxy_hops.is_empty() {
                        candidate.clear_legacy_jump_host(id)?;
                        self.form.form.as_mut().unwrap().saved_identity =
                            candidate.saved_ssh_identity(id);
                    }
                }
                if self
                    .stage_profile(candidate, settings, i18n, &keys, &mut warning, cx)
                    .is_none()
                {
                    let reason = self
                        .form
                        .form
                        .as_ref()
                        .and_then(|f| f.error.clone())
                        .unwrap_or_else(|| i18n.t("sessionManager.batch.failed"));
                    message = Some(format!("{} · {reason}", batch.name(target, i18n)));
                    anyhow::bail!("Invalid profile");
                }
                changed = true;
            }
            if candidate.staged_profile_removed_credential() {
                losses.insert("sessionManager.batch.remove_credential");
            }
            Ok(changed
                && (losses.is_empty()
                    || batch.confirmed && batch.confirmation.as_ref() == Some(&losses)))
        });
        let generation = shared.draft_generation;
        let form = shared.form.as_mut().unwrap();
        let batch = form.batch_edit.as_mut().unwrap();
        batch.confirmed = false;
        let outcome = match result {
            Ok(ProfileEdit::Unchanged) if !losses.is_empty() => {
                let details = losses
                    .iter()
                    .map(|k| i18n.t(k))
                    .collect::<Vec<_>>()
                    .join("\n");
                batch.confirmation = Some(losses);
                form.pending = true;
                Some(effect(ConnectionSubmissionEffect::ConfirmBatch {
                    generation,
                    details,
                }))
            }
            Err(_) => {
                form.error = Some(message.unwrap_or_else(|| i18n.t("sessionManager.batch.failed")));
                None
            }
            Ok(edit) => {
                if edit == ProfileEdit::DirectorySyncFailed {
                    let notice = i18n.t("sessionManager.batch.sync_warning");
                    warning = Some(match warning {
                        Some(message) => format!("{message}\n{notice}"),
                        None => notice,
                    });
                }
                Some(ConnectionSubmission {
                    persisted: edit != ProfileEdit::Unchanged,
                    warning,
                    effect: Some(ConnectionSubmissionEffect::CloseForm),
                })
            }
        };
        self.form = shared;
        cx.notify();
        outcome
    }

    fn stage_profile(
        &mut self,
        store: &mut ConnectionStore,
        settings: &PersistedSettings,
        i18n: &I18n,
        keys: &crate::batch_edit::Fields,
        warning: &mut Option<String>,
        cx: &mut Context<Self>,
    ) -> Option<()> {
        use NewConnectionSubmitAction::Save;
        match plan_form_submission(&mut self.form, Save, i18n)? {
            FormSubmission::Edit => {
                let f = self.form.form.as_mut()?;
                if f.totp_credential_id
                    .as_ref()
                    .is_some_and(|id| !store.totp_credentials().iter().any(|c| &c.id == id))
                    || f.shared_credential_id
                        .as_ref()
                        .is_some_and(|id| store.ssh_login_credential(id).is_none())
                {
                    f.error = Some(i18n.t("sessions.saved_next_hop.missing_credentials"));
                    return None;
                }
                if f.host.trim().is_empty()
                    || f.username.trim().is_empty()
                    || !f.port.trim().parse::<u16>().is_ok_and(|p| p > 0)
                {
                    f.error = Some(i18n.t("ssh.form.validation_required"));
                    return None;
                }
                if f.proxy_hops.iter().any(|hop| {
                    hop.host.trim().is_empty()
                        || hop.username.trim().is_empty()
                        || !hop.port.trim().parse::<u16>().is_ok_and(|p| p > 0)
                }) {
                    f.error = Some(i18n.t("ssh.form.proxy_jump_required"));
                    return None;
                }
                let id = self.form.editing_saved_connection_id.as_deref()?;
                let source = store.get(id)?;
                let actions = if keys.contains("login_editor") {
                    let (plan, notice) = f
                        .login_editor
                        .save(i18n)
                        .map_err(|message| f.error = Some(message))
                        .ok()?;
                    if notice.is_some() {
                        *warning = notice;
                    }
                    Some(plan)
                } else {
                    None
                };
                // A metadata edit must not turn a legacy jump reference into
                // a copied hop or read credentials for an unchanged route.
                if !keys.contains("proxy_hops") {
                    f.proxy_hops.clear();
                }
                let mut request = prepare_ssh_profile_update(f, store, id, false, i18n)
                    .map_err(|_| f.error = Some(i18n.t("sessionManager.batch.failed")))
                    .ok()?;
                if !keys.contains("proxy_hops") {
                    request.proxy_chain = source.proxy_chain.clone();
                }
                if !keys.iter().any(|k| k.starts_with("upstream_proxy_")) {
                    request.upstream_proxy = source.upstream_proxy.clone();
                }
                if !keys.contains("proxy_command") && !keys.contains("proxy_command_enabled") {
                    request.proxy_command = source.proxy_command.clone();
                }
                if !crate::batch_edit::auth_edited(keys)
                    && f.shared_credential_id.as_deref() == source.auth.shared_credential_id()
                {
                    request.auth = source.auth.clone();
                }
                store
                    .upsert_profile_with_login_actions(request, f.saved_identity, actions)
                    .ok()?;
            }
            FormSubmission::Ftp => {
                prepare_ftp_form(self.form.form.as_mut()?, store, i18n, Save, settings)?;
            }
            FormSubmission::LocalTerminal => {
                let plan = self.prepare_local_form(Save, i18n, cx)?;
                store.upsert_local_terminal_profile(plan.request).ok()?;
            }
            FormSubmission::Container => {
                self.submit_container(store, i18n, Save, cx)?;
            }
            FormSubmission::Serial => {
                self.submit_serial(store, i18n, Save, cx)?;
            }
            FormSubmission::Telnet => {
                self.submit_telnet(store, i18n, Save, cx)?;
            }
            FormSubmission::Ble => {
                self.submit_ble(store, i18n, Save, cx)?;
            }
            FormSubmission::Mosh => {
                self.submit_mosh(store, i18n, Save, cx)?;
            }
            FormSubmission::Et => {
                self.submit_et(store, i18n, Save, cx)?;
            }
            FormSubmission::RemoteDesktop => {
                self.submit_desktop(store, settings, i18n, Save, None, cx)?;
            }
            FormSubmission::StandaloneSftp => {
                self.submit_saved_sftp(store, settings, i18n, Save, cx)?;
            }
            _ => return None,
        }
        Some(())
    }
}

#[cfg(test)]
mod batch_edit_tests {
    use super::*;
    use crate::batch_edit::open;
    use crate::session_manager::SessionManagerOpenTarget::Connection;
    use gpui::AppContext;
    use serde_json::json;

    fn fixture(path: &std::path::Path) -> ConnectionStore {
        let date = "2026-01-01T00:00:00Z";
        let connections=["a","b","outside"].map(|id|json!({
            "id":id,"name":id,"host":format!("{id}.test"),"username":"ops","port":if id=="b"{2222}else{22},
            "auth":{"type":if id=="a"{"agent"}else{"keyboard_interactive"}},"created_at":date,
            "options":{
                "totp_credential_id":if id=="b"{None}else{Some("shared")},
                "login_actions":{"enabled":false,"timeout_secs":30,"steps":[{"expect":"Menu>","regex":false,"text":id,"enter":true}]}
            },
            "privilege_credentials":[{"id":format!("cred-{id}"),"connection_id":id,"label":"sudo","prompt_type":"sudo","created_at":date,"updated_at":date}]
        }));
        std::fs::write(path,json!({"connections":connections,"totp_credentials":[{"id":"shared","name":"Shared","parameters":{"algorithm":"Sha1","digits":6,"period":30},"prompt_pattern":"OTP","enabled":true,"updated_at":date,"secret_revision":"1"}]}).to_string()).unwrap();
        ConnectionStore::load(path).unwrap()
    }

    #[gpui::test]
    fn batch_edit_container_backfill_preserves_targets_until_explicit_selection(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::session_manager::SessionManagerOpenTarget::Container;
        use oxideterm_connections::ContainerProfile;
        use oxideterm_docker::{
            ContainerEntry, ContainerLaunchMode, EngineInfo, EngineKind, EngineTarget,
            PodContainerInfo,
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let profiles = [
            ("api", "main", ContainerLaunchMode::Logs),
            ("web", "proxy", ContainerLaunchMode::Attach),
        ]
        .map(|(name, pin, launch)| {
            ContainerProfile::new(
                name,
                EngineTarget::Kube {
                    context: Some("cluster".into()),
                    namespace: "prod".into(),
                },
                name,
                Some("prod".into()),
                Some(pin.into()),
                launch,
            )
        });
        let targets = profiles
            .iter()
            .map(|p| Container(p.id.clone()))
            .collect::<Vec<_>>();
        std::fs::write(
            &path,
            json!({"connections":[], "container_profiles":profiles}).to_string(),
        )
        .unwrap();
        let mut store = ConnectionStore::load(&path).unwrap();
        let entry = ContainerEntry {
            engine: EngineInfo {
                kind: EngineKind::Kube,
                label: "cluster".into(),
                socket_path: None,
                kube_context: Some("cluster".into()),
                kube_context_namespace: None,
            }
            .into(),
            pod_uid: None,
            id: "api".into(),
            name: "api".into(),
            namespace: Some("prod".into()),
            image: String::new(),
            state: "Running".into(),
            containers: ["main", "sidecar"]
                .map(|name| PodContainerInfo {
                    name: name.into(),
                    image: String::new(),
                    state: "Running".into(),
                })
                .into(),
        };
        let i18n = I18n::default();
        let flow = cx.new(ConnectionFlowEntity::new);
        flow.update(cx, |flow, cx| {
            // Discovery can still list the original pod after a different window
            // retargets the saved profile. Neither selection may overwrite it.
            let concurrent_path = dir.path().join("concurrent.json");
            for field in ["engine", "name", "namespace", "pin"] {
                let mut changed = profiles.clone();
                let other = &mut changed[1];
                match field {
                    "engine" => {
                        other.engine = EngineTarget::Kube {
                            context: Some("other".into()),
                            namespace: "prod".into(),
                        }
                    }
                    "name" => other.container_name = "worker".into(),
                    "namespace" => other.namespace = Some("test".into()),
                    _ => other.pod_container = Some("worker".into()),
                }
                std::fs::write(
                    &concurrent_path,
                    json!({"connections":[], "container_profiles":changed}).to_string(),
                )
                .unwrap();
                let live = ConnectionStore::load_read_only(&concurrent_path).unwrap();
                for key in ["container.selection", "container.pod_container"] {
                    let mut draft = open(&store, targets.clone(), &i18n).unwrap();
                    draft.container.reset_listing(vec![entry.clone()]);
                    draft.assign(key);
                    draft.container.pod_container = Some("sidecar".into());
                    let result = draft.batch_edit.as_ref().unwrap().merge(
                        &live,
                        &targets[1],
                        &draft,
                        &draft.batch_changes(),
                        &mut Default::default(),
                        &i18n,
                    );
                    assert_eq!(
                        result.unwrap_err().to_string(),
                        i18n.t("sessionManager.batch.conflict"),
                        "{field}: {key}"
                    );
                }
            }
            for explicit in [false, true] {
                let mut draft = open(&store, targets.clone(), &i18n).unwrap();
                draft.container.reset_listing(vec![entry.clone()]);
                assert_eq!(draft.container.pod_container.as_deref(), Some("main"));
                assert!(draft.batch_changes().is_empty());
                if explicit {
                    draft.assign("container.pod_container");
                    draft.container.pod_container = Some("sidecar".into());
                    draft.undo_batch("container.pod_container");
                    assert_eq!(draft.container.pod_container.as_deref(), Some("main"));
                    assert!(draft.batch_changes().is_empty());
                    draft.assign("container.pod_container");
                    draft.container.pod_container = Some("sidecar".into());
                } else {
                    draft.assign("container.selection");
                    draft.undo_batch("container.selection");
                    assert_eq!(draft.container.selected_container_index, None);
                    assert!(draft.batch_changes().is_empty());
                    draft.group = "Lab".into();
                    draft.assign("container.launch_mode");
                    assert!(!draft.mixed("container.launch_mode"));
                    draft.undo_batch("container.launch_mode");
                    assert!(draft.mixed("container.launch_mode"));
                }
                flow.replace_form(draft, cx);
                flow.submit_batch(&mut store, &PersistedSettings::default(), &i18n, cx)
                    .unwrap();
                let saved = ConnectionStore::load_read_only(&path).unwrap();
                for before in &profiles {
                    let after = saved
                        .container_profiles()
                        .iter()
                        .find(|p| p.id == before.id)
                        .unwrap();
                    assert_eq!(after.group.as_deref(), Some("Lab"));
                    assert_eq!(after.launch, before.launch);
                    if explicit {
                        assert_eq!(after.container_name, "api");
                        assert_eq!(after.pod_container.as_deref(), Some("sidecar"));
                    } else {
                        assert_eq!(after.container_name, before.container_name);
                        assert_eq!(after.pod_container, before.pod_container);
                    }
                }
            }
        });
    }

    #[gpui::test]
    fn batch_edit_et_confirms_key_and_jump_credential_loss_before_writing(
        cx: &mut gpui::TestAppContext,
    ) {
        use crate::form_state::SshAuthTab;
        use crate::session_manager::SessionManagerOpenTarget::Et;
        use oxideterm_connections::{SavedAuth, SavedEtJumphost, SavedEtProfile};
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let profiles = ["a", "b"].map(|id| {
            let mut row = SavedEtProfile::new(
                id,
                format!("{id}.test"),
                22,
                "ops",
                SavedAuth::Key {
                    key_path: "/keys/deploy".into(),
                    has_passphrase: true,
                    passphrase_keychain_id: Some(format!("key-{id}")),
                    plaintext_passphrase: None,
                },
            );
            row.id = id.into();
            row.jumphost = Some(SavedEtJumphost {
                host: "jump.test".into(),
                ssh_port: 22,
                et_port: 2022,
                username: "ops".into(),
                auth: SavedAuth::Password {
                    empty_password: false,
                    keychain_id: Some(format!("jump-{id}")),
                    plaintext_password: None,
                },
                server_executable: "etterminal".into(),
                server_fifo: None,
            });
            row
        });
        std::fs::write(
            &path,
            json!({"connections":[], "et_profiles":profiles}).to_string(),
        )
        .unwrap();
        let mut store = ConnectionStore::load(&path).unwrap();
        let unchanged = std::fs::read(&path).unwrap();
        let i18n = I18n::default();
        let settings = PersistedSettings::default();
        let flow = cx.new(ConnectionFlowEntity::new);
        flow.update(cx, |flow, cx| {
            for jump in [false, true] {
                let mut draft = open(&store, vec![Et("a".into()), Et("b".into())], &i18n).unwrap();
                if jump {
                    draft.et_jumphost_auth_tab = SshAuthTab::Agent;
                } else {
                    draft.auth_tab = SshAuthTab::Agent;
                }
                flow.replace_form(draft, cx);
                let result = flow.submit_batch(&mut store, &settings, &i18n, cx).unwrap();
                let Some(ConnectionSubmissionEffect::ConfirmBatch {
                    generation,
                    details,
                }) = result.effect
                else {
                    panic!("credential loss must be confirmed before saving")
                };
                assert_eq!(details, i18n.t("sessionManager.batch.remove_credential"));
                assert!(!flow.confirm_batch(generation, false));
                assert_eq!(std::fs::read(&path).unwrap(), unchanged);
            }
        });
    }

    #[gpui::test]
    fn batch_edit_totp_preserves_other_auth_and_confirms_only_actual_removals(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let mut store = fixture(&path);
        let original = store.clone();
        let i18n = I18n::default();
        let settings = PersistedSettings::default();
        let targets = vec![Connection("a".into()), Connection("b".into())];
        let flow = cx.new(ConnectionFlowEntity::new);
        flow.update(cx, |flow, cx| {
            let mut draft = open(&store, targets.clone(), &i18n).unwrap();
            assert!(
                draft.mixed("login_editor")
                    && draft.mixed("auth_tab")
                    && draft.mixed("totp_credential_id")
            );
            draft.assign("login_editor");
            draft.login_editor.enabled = true;
            draft.totp_credential_id = Some("shared".into());
            draft.undo_batch("login_editor");
            assert!(draft.mixed("login_editor"));
            flow.replace_form(draft, cx);
            let result = flow.submit_batch(&mut store, &settings, &i18n, cx).unwrap();
            assert!(matches!(
                result.effect,
                Some(ConnectionSubmissionEffect::CloseForm)
            ));
            let saved = ConnectionStore::load_read_only(&path).unwrap();
            for id in ["a", "b", "outside"] {
                let row = saved.get(id).unwrap();
                let before = original.get(id).unwrap();
                assert_eq!(row.options.totp_credential_id.as_deref(), Some("shared"));
                assert_eq!(row.auth, before.auth);
                assert_eq!(
                    row.options.login_actions.as_ref().unwrap().steps[0].text,
                    id
                );
                if id != "b" {
                    assert_eq!(row.updated_at, before.updated_at);
                }
            }
            let mut draft = open(&store, targets, &i18n).unwrap();
            draft.assign("login_editor");
            flow.replace_form(draft, cx);
            let unchanged = std::fs::read(&path).unwrap();
            for accept in [false, true] {
                let result = flow.submit_batch(&mut store, &settings, &i18n, cx).unwrap();
                let Some(ConnectionSubmissionEffect::ConfirmBatch { generation, .. }) =
                    result.effect
                else {
                    panic!("expected removal confirmation")
                };
                assert_eq!(std::fs::read(&path).unwrap(), unchanged);
                assert_eq!(flow.confirm_batch(generation, accept), accept);
            }
            flow.submit_batch(&mut store, &settings, &i18n, cx).unwrap();
            let saved = ConnectionStore::load_read_only(&path).unwrap();
            assert!(saved.get("a").unwrap().options.login_actions.is_none());
            assert!(saved.get("b").unwrap().options.login_actions.is_none());
            assert_eq!(
                saved
                    .get("outside")
                    .unwrap()
                    .options
                    .login_actions
                    .as_ref()
                    .unwrap()
                    .steps[0]
                    .text,
                "outside"
            );
        });
    }

    #[gpui::test]
    fn batch_edit_login_requires_confirmation_for_partial_deletion_but_not_reordering(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let connections = ["a", "b"].map(|id| {
            json!({
                "id":id, "name":id, "host":"host.test", "username":"ops", "port":22,
                "auth":{"type":"agent"}, "created_at":"2026-01-01T00:00:00Z",
                "options":{"login_actions":{"enabled":false,"timeout_secs":30,"steps":[
                    {"expect":"Menu>", "regex":false, "text":"first", "enter":true},
                    {"expect":"Next>", "regex":false, "text":"second", "enter":true}
                ]}}
            })
        });
        std::fs::write(&path, json!({"connections":connections}).to_string()).unwrap();
        let mut store = ConnectionStore::load(&path).unwrap();
        let targets = vec![Connection("a".into()), Connection("b".into())];
        let i18n = I18n::default();
        let settings = PersistedSettings::default();
        let flow = cx.new(ConnectionFlowEntity::new);
        flow.update(cx, |flow, cx| {
            let mut draft = open(&store, targets.clone(), &i18n).unwrap();
            draft.login_editor.steps.swap(0, 1);
            draft.login_editor.steps[0].text = "edited".into();
            flow.replace_form(draft, cx);
            let result = flow.submit_batch(&mut store, &settings, &i18n, cx).unwrap();
            assert!(matches!(
                result.effect,
                Some(ConnectionSubmissionEffect::CloseForm)
            ));
            let before = std::fs::read(&path).unwrap();
            for replace in [false, true] {
                let mut draft = open(&store, targets.clone(), &i18n).unwrap();
                let steps = &mut draft.login_editor.steps;
                assert_eq!(steps[0].expect, "Next>");
                assert_eq!(steps[0].text, "edited");
                steps.remove(1);
                if replace {
                    let mut new_step = crate::login_actions::empty_step();
                    new_step.expect = "New>".into();
                    new_step.text = "new".into();
                    steps.push(new_step);
                }
                flow.replace_form(draft, cx);
                let result = flow.submit_batch(&mut store, &settings, &i18n, cx).unwrap();
                let Some(ConnectionSubmissionEffect::ConfirmBatch {
                    generation,
                    details,
                }) = result.effect
                else {
                    panic!("a removed literal step needs confirmation");
                };
                assert_eq!(details, i18n.t("sessionManager.batch.remove_login"));
                assert_eq!(flow.confirm_batch(generation, replace), replace);
                assert_eq!(std::fs::read(&path).unwrap(), before);
            }
            flow.submit_batch(&mut store, &settings, &i18n, cx).unwrap();
            let saved = ConnectionStore::load_read_only(&path).unwrap();
            for id in ["a", "b"] {
                let plan = saved
                    .get(id)
                    .unwrap()
                    .options
                    .login_actions
                    .as_ref()
                    .unwrap();
                assert_eq!(
                    plan.steps
                        .iter()
                        .map(|s| s.text.as_str())
                        .collect::<Vec<_>>(),
                    ["edited", "new"]
                );
            }
        });
    }

    #[gpui::test]
    fn batch_edit_login_step_checks_credential_ownership_and_other_window_writes(
        cx: &mut gpui::TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("connections.json");
        let mut store = fixture(&path);
        let i18n = I18n::default();
        let settings = PersistedSettings::default();
        let targets = vec![Connection("a".into()), Connection("b".into())];
        let flow = cx.new(ConnectionFlowEntity::new);
        flow.update(cx, |flow, cx| {
            let mut draft = open(&store, targets.clone(), &i18n).unwrap();
            draft.assign("login_editor");
            let step = draft.login_editor.current_mut();
            step.expect = "Password:".into();
            step.credential_id = Some(String::new());
            for id in ["a", "b"] {
                step.batch_credentials.insert(id.into(), "cred-a".into());
            }
            flow.replace_form(draft, cx);
            let bytes = std::fs::read(&path).unwrap();
            assert!(
                flow.submit_batch(&mut store, &settings, &i18n, cx)
                    .is_none()
            );
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
            flow.form
                .form
                .as_mut()
                .unwrap()
                .login_editor
                .current_mut()
                .batch_credentials
                .insert("b".into(), "cred-b".into());
            flow.submit_batch(&mut store, &settings, &i18n, cx).unwrap();
            for id in ["a", "b"] {
                let plan = store
                    .get(id)
                    .unwrap()
                    .options
                    .login_actions
                    .as_ref()
                    .unwrap();
                assert!(!plan.enabled);
                assert_eq!(plan.steps[0].credential_id, Some(format!("cred-{id}")));
            }
            let mut draft = open(&store, targets, &i18n).unwrap();
            assert!(!draft.mixed("login_editor"));
            draft.login_editor.timeout = "45".into();
            flow.replace_form(draft, cx);
            let mut other = ConnectionStore::load(&path).unwrap();
            let mut edit =
                crate::configuration::form_from_saved_connection(other.get("b").unwrap(), None);
            edit.notes = "concurrent".into();
            let request = prepare_ssh_profile_update(&mut edit, &other, "b", false, &i18n).unwrap();
            other
                .upsert_profile_with_login_actions(request, None, None)
                .unwrap();
            flow.submit_batch(&mut store, &settings, &i18n, cx).unwrap();
            assert_eq!(store.get("b").unwrap().notes.as_deref(), Some("concurrent"));
            let mut conflict = open(
                &store,
                vec![Connection("a".into()), Connection("b".into())],
                &i18n,
            )
            .unwrap();
            conflict.notes = "bulk".into();
            flow.replace_form(conflict, cx);
            edit.notes = "second change".into();
            let request = prepare_ssh_profile_update(&mut edit, &store, "b", false, &i18n).unwrap();
            store
                .upsert_profile_with_login_actions(request, None, None)
                .unwrap();
            assert!(
                flow.submit_batch(&mut store, &settings, &i18n, cx)
                    .is_none()
            );
            assert_eq!(
                store.get("b").unwrap().notes.as_deref(),
                Some("second change")
            );
            assert_eq!(store.get("a").unwrap().notes, None);
        });
    }
}
