use super::*;
use oxideterm_gpui_ui::motion::ExitPhase;
use oxideterm_secret_store::LegacyVaultTarget;
use oxideterm_secret_store::vault::{self, VaultError, VaultStatusSnapshot};

#[derive(Clone, Copy, Eq, PartialEq)]
pub enum VaultPasswordDialogMode {
    EnableMasterPassword,
    ChangeMasterPassword,
}

impl VaultPasswordDialogMode {
    pub(crate) fn title(self) -> &'static str {
        match self {
            Self::EnableMasterPassword => "settings_view.vault.set_password",
            Self::ChangeMasterPassword => "settings_view.vault.change_password",
        }
    }

    fn first_input(self) -> SettingsInput {
        match self {
            Self::EnableMasterPassword => SettingsInput::VaultNewPassword,
            Self::ChangeMasterPassword => SettingsInput::VaultCurrentPassword,
        }
    }
}

#[derive(Clone, Copy)]
pub enum VaultSettingsRequest {
    Open(VaultPasswordDialogMode),
    Submit,
    Cancel,
    CycleInput { backwards: bool },
    SetOsAutoUnlock(bool),
    RemoveMasterPassword,
    DisableLegacyOsFallback,
}

#[derive(Clone, Copy)]
pub(crate) enum VaultSettingsAction {
    Password,
    AutoUnlock,
    RemovePassword,
    DisableLegacyLookup,
}

impl SettingsWorkspaceEntity {
    pub fn handle_vault_request(
        &mut self,
        request: VaultSettingsRequest,
        runtime: Arc<tokio::runtime::Runtime>,
        exit_delay: Duration,
        targets: impl FnOnce(&gpui::App) -> Result<Vec<LegacyVaultTarget>, VaultError>,
        i18n: &oxideterm_i18n::I18n,
        cx: &mut Context<Self>,
    ) {
        if self.vault_status.is_none() || self.vault_action_pending.is_some() {
            return;
        }
        match request {
            VaultSettingsRequest::Open(mode) => {
                self.vault_dialog_exit_task = None;
                self.vault_dialog_presence.reopen();
                self.clear_vault_passwords();
                self.vault_dialog = Some(mode);
                self.vault_action_error = None;
                self.focus_settings_entity_input(mode.first_input(), cx);
            }
            VaultSettingsRequest::Submit => {
                self.submit_vault_password_dialog(runtime, exit_delay, cx)
            }
            VaultSettingsRequest::Cancel => self.close_vault_password_dialog(exit_delay, cx),
            VaultSettingsRequest::CycleInput { backwards } => {
                if let Some(mode) = self.vault_dialog {
                    use SettingsInput::{
                        VaultConfirmPassword, VaultCurrentPassword, VaultNewPassword,
                    };
                    let next = match (self.settings_focused_input, backwards) {
                        (Some(VaultCurrentPassword), false)
                        | (Some(VaultConfirmPassword), true) => VaultNewPassword,
                        (Some(VaultNewPassword), false) | (Some(VaultCurrentPassword), true) => {
                            VaultConfirmPassword
                        }
                        (Some(VaultNewPassword), true)
                            if mode == VaultPasswordDialogMode::EnableMasterPassword =>
                        {
                            VaultConfirmPassword
                        }
                        _ => mode.first_input(),
                    };
                    self.focus_settings_entity_input(next, cx);
                }
            }
            VaultSettingsRequest::SetOsAutoUnlock(enabled) => {
                self.set_vault_os_auto_unlock(runtime, enabled, cx)
            }
            VaultSettingsRequest::RemoveMasterPassword => {
                self.remove_vault_master_password(runtime, cx)
            }
            VaultSettingsRequest::DisableLegacyOsFallback => {
                self.disable_vault_legacy_os_fallback(runtime, targets(cx), i18n, cx)
            }
        }
    }

    pub(super) fn can_edit_vault_input(&self, input: SettingsInput) -> bool {
        self.vault_action_pending.is_none()
            && self.vault_dialog_presence.phase() == ExitPhase::Visible
            && self.vault_dialog.is_some_and(|mode| {
                input != SettingsInput::VaultCurrentPassword
                    || mode == VaultPasswordDialogMode::ChangeMasterPassword
            })
    }

    fn submit_vault_password_dialog(
        &mut self,
        runtime: Arc<tokio::runtime::Runtime>,
        exit_delay: Duration,
        cx: &mut Context<Self>,
    ) {
        let Some(mode) = self.vault_dialog else {
            return;
        };
        if self.vault_dialog_presence.phase() != ExitPhase::Visible {
            return;
        }

        // Move the two worker inputs without copying. Confirmation never leaves the entity;
        // even a rejected submission drops both moved buffers before returning to the UI.
        let current = std::mem::take(&mut self.vault_current_password);
        let new = std::mem::take(&mut self.vault_new_password);
        let error = if mode == VaultPasswordDialogMode::ChangeMasterPassword && current.is_empty() {
            Some("settings_view.vault.current_required")
        } else if new.encode_utf16().count() < 6 {
            Some("settings_view.general.app_lock_password_too_short")
        } else if new != self.vault_confirm_password {
            Some("settings_view.general.app_lock_password_mismatch")
        } else {
            None
        };
        self.vault_confirm_password.zeroize();
        if let Some(error) = error {
            self.vault_action_error = Some(error.to_owned());
            self.settings_focused_input = Some(mode.first_input());
            cx.notify();
            return;
        }
        self.settings_focused_input = None;
        self.run_vault_action(
            runtime,
            VaultSettingsAction::Password,
            Some(exit_delay),
            move || match mode {
                VaultPasswordDialogMode::EnableMasterPassword => {
                    vault::enable_master_password(new.as_str(), false)
                }
                VaultPasswordDialogMode::ChangeMasterPassword => {
                    vault::change_master_password(current.as_str(), new.as_str())
                }
            },
            cx,
        );
    }

    fn set_vault_os_auto_unlock(
        &mut self,
        runtime: Arc<tokio::runtime::Runtime>,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        self.run_vault_action(
            runtime,
            VaultSettingsAction::AutoUnlock,
            None,
            move || vault::set_os_auto_unlock(enabled),
            cx,
        );
    }

    fn remove_vault_master_password(
        &mut self,
        runtime: Arc<tokio::runtime::Runtime>,
        cx: &mut Context<Self>,
    ) {
        self.run_vault_action(
            runtime,
            VaultSettingsAction::RemovePassword,
            None,
            vault::remove_master_password,
            cx,
        );
    }

    fn disable_vault_legacy_os_fallback(
        &mut self,
        runtime: Arc<tokio::runtime::Runtime>,
        targets: Result<Vec<LegacyVaultTarget>, VaultError>,
        _i18n: &oxideterm_i18n::I18n,
        cx: &mut Context<Self>,
    ) {
        let Some(vault_path) = self.vault_status.as_ref().and_then(|s| s.path.clone()) else {
            return;
        };
        #[cfg(target_os = "macos")]
        let reason = _i18n.t("settings_view.vault.stop_legacy_lookup");
        self.run_vault_action(
            runtime,
            VaultSettingsAction::DisableLegacyLookup,
            None,
            move || {
                let mut targets = targets?;
                #[cfg(target_os = "macos")]
                if !vault::is_password_only_unlocked() {
                    oxideterm_secret_store::require_device_owner(&reason)
                        .map_err(|_| VaultError::OsKeychainUnavailable)?;
                }
                // Neither the protected inventory nor a credential value enters the UI entity.
                targets.extend(
                    oxideterm_ai::AiProviderKeyStore::new()
                        .legacy_inventory_targets()
                        .map_err(|error| {
                            error
                                .downcast::<VaultError>()
                                .unwrap_or(VaultError::InvalidOperation(
                                    "cannot read protected inventory",
                                ))
                        })?,
                );
                targets.extend(
                    oxideterm_audit::PlatformAuditKeyProvider::legacy_vault_target(
                        &vault_path.with_file_name("audit.sqlite3"),
                    )
                    .map_err(|_| VaultError::InvalidOperation("cannot read audit key metadata"))?,
                );
                targets.sort_unstable();
                targets.dedup();
                for target in targets {
                    target.migrate()?;
                }
                vault::disable_legacy_os_fallback()
            },
            cx,
        );
    }

    fn run_vault_action(
        &mut self,
        runtime: Arc<tokio::runtime::Runtime>,
        action: VaultSettingsAction,
        close_after: Option<Duration>,
        work: impl FnOnce() -> Result<VaultStatusSnapshot, VaultError> + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.vault_action_error = None;
        self.vault_action_pending = Some(action);
        self.vault_action_task = Some(cx.spawn(async move |settings, cx| {
            let result = runtime
                .spawn_blocking(move || match work() {
                    Ok(status) => (status, None),
                    Err(error) => {
                        let key = match error {
                            VaultError::InvalidPassword => {
                                "settings_view.general.app_lock_incorrect_password"
                            }
                            VaultError::OsKeychainUnavailable => {
                                "settings_view.vault.keychain_unavailable"
                            }
                            _ => "settings_view.vault.update_failed",
                        };
                        // A header write may have been published before a durability error.
                        (vault::status_snapshot(), Some(key))
                    }
                })
                .await;
            let _ = settings.update(cx, |settings, cx| {
                settings.vault_action_task = None;
                settings.vault_action_pending = None;
                let error = match result {
                    Ok((status, error)) => {
                        settings.vault_status = status.initialized.then_some(status);
                        error
                    }
                    Err(_) => Some("settings_view.vault.update_failed"),
                };
                settings.vault_action_error = error.map(str::to_owned);
                if error.is_none()
                    && let Some(delay) = close_after
                {
                    settings.close_vault_password_dialog(delay, cx);
                } else if let Some(mode) = settings.vault_dialog {
                    settings.settings_focused_input = Some(mode.first_input());
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn clear_vault_passwords(&mut self) {
        self.vault_current_password.zeroize();
        self.vault_new_password.zeroize();
        self.vault_confirm_password.zeroize();
    }

    pub fn dismiss_vault_password_dialog(&mut self, cx: &mut Context<Self>) {
        if self.vault_dialog.take().is_some() {
            self.vault_dialog_exit_task = None;
            self.clear_vault_passwords();
            if self
                .settings_focused_input
                .is_some_and(SettingsInput::is_vault_password)
            {
                self.settings_focused_input = None;
            }
            self.vault_action_error = None;
            cx.notify();
        }
    }

    fn close_vault_password_dialog(&mut self, delay: Duration, cx: &mut Context<Self>) {
        if self.vault_dialog.is_none() {
            return;
        }
        let Some(generation) = self.vault_dialog_presence.begin_exit() else {
            return;
        };
        self.clear_vault_passwords();
        self.settings_focused_input = None;
        self.vault_action_error = None;
        if delay.is_zero() {
            self.vault_dialog = None;
        } else {
            self.vault_dialog_exit_task = Some(cx.spawn(async move |settings, cx| {
                cx.background_executor().timer(delay).await;
                let _ = settings.update(cx, |settings, cx| {
                    if settings.vault_dialog_presence.finish_exit(generation) {
                        settings.vault_dialog = None;
                        settings.vault_dialog_exit_task = None;
                        cx.notify();
                    }
                });
            }));
        }
        cx.notify();
    }
}
