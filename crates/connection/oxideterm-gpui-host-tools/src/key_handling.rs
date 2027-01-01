use super::*;
use gpui::Keystroke;
use oxideterm_gpui_ui::motion::{ExitPhase, MotionDuration, duration};

#[derive(Clone, Copy)]
pub enum HostToolsKeyRoute {
    FocusedInput,
    Sidebar { selector_visible: bool },
    WindowModal(HostToolsWindowModalSnapshot),
    Redis,
}

#[derive(Clone, Copy)]
pub enum HostToolsConfirmKey {
    Cancel,
    Confirm,
    Handled,
}

#[derive(Default)]
pub struct HostToolsKeyOutcome {
    pub handled: bool,
    pub clear_ime: bool,
    pub clear_confirm_focus: bool,
    pub notices: Vec<HostToolsNotice>,
}

impl HostToolsKeyOutcome {
    fn handled() -> Self {
        Self {
            handled: true,
            ..Self::default()
        }
    }

    fn clear_ime() -> Self {
        Self {
            clear_ime: true,
            ..Self::handled()
        }
    }
}

impl HostToolsEntity {
    pub fn uses_confirm_footer(&self, route: HostToolsKeyRoute) -> bool {
        use HostToolsWindowModalSnapshot::*;
        match route {
            HostToolsKeyRoute::WindowModal(
                ProcessConfirm(phase)
                | ContainerConfirm(phase)
                | ServiceConfirm(phase)
                | TmuxConfirm(phase)
                | MuxConfirm(phase)
                | ScheduleConfirm(phase)
                | PackageConfirm(phase),
            ) => phase == ExitPhase::Visible,
            HostToolsKeyRoute::WindowModal(_) => false,
            _ => self.redis_delete_open(),
        }
    }

    pub fn handle_search_or_input_key(
        &mut self,
        route: HostToolsKeyRoute,
        key: &Keystroke,
        confirm: Option<HostToolsConfirmKey>,
        i18n: &I18n,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> HostToolsKeyOutcome {
        if matches!(
            route,
            HostToolsKeyRoute::Sidebar {
                selector_visible: true
            }
        ) && self.handle_connection_selector_key(key, cx)
        {
            return HostToolsKeyOutcome::handled();
        }
        if self.host_tmux.user.menu_open && key.key == "escape" && !key.modifiers.platform {
            self.close_mux_user_menu(cx);
            return HostToolsKeyOutcome::handled();
        }
        if !matches!(route, HostToolsKeyRoute::Redis) && self.blur_search_on_escape(key, cx) {
            return HostToolsKeyOutcome::clear_ime();
        }
        let redis = self.handle_redis_key(key, confirm, cx);
        if redis.handled
            || matches!(
                route,
                HostToolsKeyRoute::FocusedInput | HostToolsKeyRoute::Redis
            )
        {
            return redis;
        }
        if self.ui.host_tmux_input_dialog.is_some() {
            let outcome = self.handle_dialog_input_key(
                HostToolsWindowModalSnapshot::TmuxInput,
                key,
                i18n,
                window,
                cx,
            );
            if outcome.handled {
                return outcome;
            }
        }
        if self.ui.host_mux_input_dialog.is_some() {
            return self.handle_dialog_input_key(
                HostToolsWindowModalSnapshot::MuxInput,
                key,
                i18n,
                window,
                cx,
            );
        }
        if self.ui.host_mux_sudo_dialog.is_some() {
            return self.handle_dialog_input_key(
                HostToolsWindowModalSnapshot::SudoPassword,
                key,
                i18n,
                window,
                cx,
            );
        }
        HostToolsKeyOutcome::default()
    }

    fn blur_search_on_escape(&mut self, key: &Keystroke, cx: &mut Context<Self>) -> bool {
        use HostToolsTextInput::*;
        if key.key == "escape"
            && !key.modifiers.platform
            && matches!(
                self.ui.focused_input,
                Some(
                    ProcessSearch
                        | ProcessRenice
                        | ContainerSearch
                        | ServiceSearch
                        | LogSearch
                        | TmuxSearch
                        | PortSearch
                        | ScheduleSearch
                        | FilesystemSearch
                        | PackageSearch
                ),
            )
        {
            self.blur_input(cx);
            return true;
        }
        false
    }

    pub fn handle_window_modal_key(
        &mut self,
        modal: HostToolsWindowModalSnapshot,
        key: &Keystroke,
        confirm: Option<HostToolsConfirmKey>,
        tokens: &ThemeTokens,
        i18n: &I18n,
        runtime: &HostToolsRuntime,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> HostToolsKeyOutcome {
        use HostToolsWindowModalSnapshot::*;
        match modal {
            ContainerInput | TmuxInput | MuxInput | SudoPassword => {
                return self.handle_dialog_input_key(modal, key, i18n, window, cx);
            }
            ServiceLogs | ScheduleLogs => {
                if self.ui.input_is_focused(HostToolsTextInput::LogSearch)
                    && self.blur_search_on_escape(key, cx)
                {
                    return HostToolsKeyOutcome::clear_ime();
                }
                if key.key == "escape" {
                    match modal {
                        ServiceLogs => self.dismiss_service_logs_dialog(cx),
                        ScheduleLogs => self.dismiss_schedule_logs_dialog(cx),
                        _ => unreachable!(),
                    };
                    return HostToolsKeyOutcome::clear_ime();
                }
                return HostToolsKeyOutcome::handled();
            }
            ContainerText | MuxRead => {
                if key.key == "escape" {
                    match modal {
                        ContainerText => self.dismiss_container_text_dialog(cx),
                        MuxRead => self.dismiss_mux_read_dialog(cx),
                        _ => unreachable!(),
                    };
                    return HostToolsKeyOutcome::clear_ime();
                }
                return HostToolsKeyOutcome::handled();
            }
            _ => {}
        }

        let Some(confirm) = confirm else {
            return HostToolsKeyOutcome::default();
        };
        let mut outcome = HostToolsKeyOutcome::handled();
        let delay = duration(tokens, MotionDuration::Control);
        match confirm {
            HostToolsConfirmKey::Handled => return outcome,
            HostToolsConfirmKey::Cancel => {
                match modal {
                    ProcessConfirm(_) => self.begin_process_confirm_exit(delay, cx),
                    ContainerConfirm(_) => self.begin_container_confirm_exit(delay, cx),
                    ServiceConfirm(_) => self.begin_service_confirm_exit(delay, cx),
                    TmuxConfirm(_) => self.begin_tmux_confirm_exit(delay, cx),
                    MuxConfirm(_) => self.begin_mux_confirm_exit(delay, cx),
                    ScheduleConfirm(_) => self.begin_schedule_confirm_exit(delay, cx),
                    PackageConfirm(_) => self.begin_package_confirm_exit(delay, cx),
                    _ => unreachable!(),
                };
            }
            HostToolsConfirmKey::Confirm => match modal {
                ProcessConfirm(_) => {
                    outcome.notices = self.confirm_process_action(delay, runtime.clone(), cx)
                }
                ContainerConfirm(_) => self.confirm_container_action_from_view(delay, cx),
                ServiceConfirm(_) => {
                    outcome.notices = self.confirm_service_action(delay, runtime.clone(), cx)
                }
                TmuxConfirm(_) => self.confirm_tmux_action_from_view(delay, cx),
                MuxConfirm(_) => self.confirm_mux_action_from_view(delay, cx),
                ScheduleConfirm(_) => self.confirm_schedule_action_from_view(delay, cx),
                PackageConfirm(_) => {
                    self.confirm_package_uninstall_in_terminal(i18n, delay, window, cx)
                }
                _ => unreachable!(),
            },
        }
        outcome.clear_confirm_focus = true;
        outcome
    }

    fn handle_dialog_input_key(
        &mut self,
        modal: HostToolsWindowModalSnapshot,
        key: &Keystroke,
        i18n: &I18n,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> HostToolsKeyOutcome {
        use HostToolsWindowModalSnapshot::*;
        if key.modifiers.platform {
            return HostToolsKeyOutcome::default();
        }
        // The window offers composition keys to the IME before this route.
        match key.key.as_str() {
            "escape" => {
                match modal {
                    ContainerInput => self.dismiss_container_input_dialog(cx),
                    TmuxInput => self.dismiss_tmux_input_dialog(cx),
                    MuxInput => self.dismiss_mux_input_dialog(cx),
                    SudoPassword => self.dismiss_mux_sudo_dialog(cx),
                    _ => unreachable!(),
                }
                HostToolsKeyOutcome::clear_ime()
            }
            "enter" => HostToolsKeyOutcome {
                clear_ime: self.submit_dialog_input(modal, i18n, window, cx),
                ..HostToolsKeyOutcome::handled()
            },
            _ => HostToolsKeyOutcome::default(),
        }
    }

    pub(crate) fn submit_dialog_input(
        &mut self,
        modal: HostToolsWindowModalSnapshot,
        i18n: &I18n,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use HostToolsWindowModalSnapshot::*;
        match modal {
            ContainerInput => self.submit_container_input(i18n, window, cx),
            TmuxInput => {
                self.submit_tmux_input_from_view(cx);
                true
            }
            MuxInput => {
                let handled = self.submit_mux_input(i18n, window, cx);
                handled || self.ui.host_mux_input_dialog.is_none()
            }
            SudoPassword => self.submit_mux_sudo_password(cx),
            _ => unreachable!(),
        }
    }

    fn submit_container_input(
        &mut self,
        i18n: &I18n,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(dialog) = self.ui.host_container_input_dialog.as_ref() else {
            return false;
        };
        let value = dialog.value.trim();
        if value.is_empty() {
            return false;
        }
        let (kind, registry, value, run) = (
            dialog.kind.clone(),
            dialog.registry.trim().to_owned(),
            value.to_owned(),
            dialog.run.clone(),
        );
        self.dismiss_container_input_dialog(cx);
        self.confirm_container_input_dialog(
            kind,
            registry,
            value,
            run,
            i18n.t("sidebar.host_container.toast.terminal_opened"),
            i18n.t("sidebar.host_tools_polling.terminal_failed"),
            window,
            cx,
        );
        true
    }

    fn handle_redis_key(
        &mut self,
        key: &Keystroke,
        confirm: Option<HostToolsConfirmKey>,
        cx: &mut Context<Self>,
    ) -> HostToolsKeyOutcome {
        use HostToolsTextInput::*;
        if self.redis_delete_open() {
            return match confirm {
                Some(HostToolsConfirmKey::Cancel) => {
                    self.dismiss_redis_delete(cx);
                    HostToolsKeyOutcome::clear_ime()
                }
                Some(HostToolsConfirmKey::Confirm) => {
                    self.confirm_redis_delete(cx);
                    HostToolsKeyOutcome {
                        clear_confirm_focus: true,
                        ..HostToolsKeyOutcome::clear_ime()
                    }
                }
                Some(HostToolsConfirmKey::Handled) => HostToolsKeyOutcome::handled(),
                None => HostToolsKeyOutcome::default(),
            };
        }

        let focused = self.ui.focused_input;
        let escape = key.key == "escape" && !key.modifiers.platform;
        let submit = matches!(key.key.as_str(), "enter" | "return");
        if matches!(focused, Some(RedisSearch | RedisPassword)) {
            if submit {
                // Search only filters the loaded scan; Enter requests a fresh result.
                self.request_redis_keys_for_selected(cx);
                return if focused == Some(RedisPassword) {
                    HostToolsKeyOutcome::clear_ime()
                } else {
                    HostToolsKeyOutcome::handled()
                };
            }
            if escape {
                self.blur_input(cx);
                return HostToolsKeyOutcome::clear_ime();
            }
            return HostToolsKeyOutcome::default();
        }

        let create_focused = matches!(
            focused,
            Some(
                RedisCreateKeyName | RedisCreateKeyValue | RedisCreateKeyField | RedisCreateKeyTtl
            )
        );
        if create_focused || matches!(focused, Some(RedisSetValue | RedisTtl | RedisRename)) {
            if escape {
                match focused {
                    Some(RedisSetValue) => self.dismiss_redis_set_value(cx),
                    Some(RedisTtl) => self.dismiss_redis_ttl_edit(cx),
                    Some(RedisRename) => self.dismiss_redis_rename(cx),
                    _ => self.dismiss_redis_create_key(cx),
                }
                return HostToolsKeyOutcome::clear_ime();
            }
            // Enter belongs to the multiline value editor; its footer saves.
            if submit && focused != Some(RedisSetValue) {
                match focused {
                    Some(RedisTtl) => self.submit_redis_ttl(cx),
                    Some(RedisRename) => self.submit_redis_rename(cx),
                    _ => self.submit_redis_create_key(cx),
                }
                return HostToolsKeyOutcome::clear_ime();
            }
            return HostToolsKeyOutcome::default();
        }

        if !escape {
            return HostToolsKeyOutcome::default();
        }
        // Inline TTL and rename edits close before their value viewer.
        if self.redis_create_key_open() {
            self.dismiss_redis_create_key(cx);
        } else if self.redis_ttl_edit_open() {
            self.dismiss_redis_ttl_edit(cx);
        } else if self.redis_rename_open() {
            self.dismiss_redis_rename(cx);
        } else if self.redis_value_dialog_open() {
            self.dismiss_redis_value(cx);
        } else if self.redis_set_value_open() {
            self.dismiss_redis_set_value(cx);
        } else {
            return HostToolsKeyOutcome::default();
        }
        HostToolsKeyOutcome::clear_ime()
    }
}
