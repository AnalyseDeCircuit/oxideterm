use super::*;

impl CloudSyncPageRenderer {
    pub(super) fn render_cloud_sync_config_connection_card(&self, cx: &mut App) -> AnyElement {
        let (
            config_rows,
            auto_upload_enabled,
            busy,
            local_file_mode,
            backend_type,
            github_oauth_disabled,
            microsoft_oauth_disabled,
            google_oauth_disabled,
            form_dirty,
        ) = {
            let cloud_sync = self.cloud_sync.read(cx);
            let form = &cloud_sync.view.form;
            let saved = &cloud_sync.controller.store.state().settings;
            let busy = cloud_sync.operation_in_flight();
            (
                cloud_sync_config_rows(&form.backend_type, &form.auth_mode),
                form.auto_upload_enabled,
                busy,
                cloud_sync.view.local_file_mode,
                form.backend_type.clone(),
                busy || form.github_oauth_client_id.trim().is_empty(),
                busy || form.microsoft_oauth_client_id.trim().is_empty(),
                busy || form.google_oauth_client_id.trim().is_empty(),
                cloud_sync_form_is_dirty(form, saved, cloud_sync.view.local_file_mode),
            )
        };
        let mut storage_rows = Vec::new();
        let mut encryption_rows = Vec::new();
        let mut behavior_rows = Vec::new();
        for row in config_rows {
            if local_file_mode
                && !matches!(
                    &row,
                    CloudSyncConfigRow::BackendSelect | CloudSyncConfigRow::ConflictSelect
                )
                && !matches!(&row, CloudSyncConfigRow::Secret(field) if field.secret_key == secret_keys::SYNC_PASSWORD)
            {
                continue;
            }
            match row {
                CloudSyncConfigRow::BackendSelect => {
                    storage_rows.push(self.render_backend_select(cx));
                }
                CloudSyncConfigRow::AuthModeSelect => {
                    storage_rows.push(self.render_auth_mode_select(cx));
                }
                CloudSyncConfigRow::Text(field) => {
                    storage_rows.push(self.render_text_field(
                        field.label_key,
                        field.input,
                        field.placeholder_key,
                        false,
                        cx,
                    ));
                }
                CloudSyncConfigRow::Secret(field) => {
                    let rendered = self.render_secret_field(
                        field.label_key,
                        field.input,
                        field.placeholder_key,
                        field.secret_key,
                        cx,
                    );
                    if field.secret_key == secret_keys::SYNC_PASSWORD {
                        encryption_rows.push(rendered);
                    } else {
                        storage_rows.push(rendered);
                    }
                }
                CloudSyncConfigRow::AutoUploadToggle => {
                    behavior_rows.push(self.render_form_toggle(
                        "plugin.cloud_sync.settings.auto_upload_enabled",
                        auto_upload_enabled,
                        {
                            let cloud_sync = self.cloud_sync.clone();
                            move |_event, _window, cx| {
                                cloud_sync.update(cx, |cloud_sync, cx| {
                                    cloud_sync.view.form.auto_upload_enabled =
                                        !cloud_sync.view.form.auto_upload_enabled;
                                    cloud_sync.clear_select_focus();
                                    cx.notify();
                                });
                                cx.stop_propagation();
                            }
                        },
                        cx,
                    ));
                }
                CloudSyncConfigRow::ConflictSelect => {
                    behavior_rows.push(self.render_conflict_select(cx));
                }
            }
        }
        let oauth_button = if local_file_mode {
            None
        } else {
            match backend_type {
                BackendType::GithubGist => Some(self.render_cloud_sync_toolbar_button(
                    "lucide/key-round.svg",
                    "plugin.cloud_sync.actions.github_oauth_login",
                    CloudSyncActionTone::Muted,
                    github_oauth_disabled,
                    self.intent_listener(CloudSyncUiIntent::StartGithubOauth),
                )),
                BackendType::OneDrive => Some(self.render_cloud_sync_toolbar_button(
                    "lucide/key-round.svg",
                    "plugin.cloud_sync.actions.microsoft_oauth_login",
                    CloudSyncActionTone::Muted,
                    microsoft_oauth_disabled,
                    self.intent_listener(CloudSyncUiIntent::StartMicrosoftOauth),
                )),
                BackendType::GoogleDrive => Some(self.render_cloud_sync_toolbar_button(
                    "lucide/key-round.svg",
                    "plugin.cloud_sync.actions.google_oauth_login",
                    CloudSyncActionTone::Muted,
                    google_oauth_disabled,
                    self.intent_listener(CloudSyncUiIntent::StartGoogleOauth),
                )),
                _ => None,
            }
        };
        let theme = self.tokens.ui;
        let sub_heading = |key: &str| {
            div()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(theme.text_muted))
                .child(self.i18n.t(key))
        };
        let mut card = self
            .render
            .plugin_card()
            .child(cloud_sync_form_grid(storage_rows))
            .when_some(oauth_button, |card, button| {
                card.child(div().flex().items_center().child(button))
            });
        if !encryption_rows.is_empty() {
            card = card
                .child(div().w_full().h(px(1.0)).bg(rgb(theme.border)))
                .child(sub_heading("plugin.cloud_sync.sections.encryption"))
                .child(cloud_sync_form_grid(encryption_rows));
        }
        if !behavior_rows.is_empty() {
            card = card
                .child(div().w_full().h(px(1.0)).bg(rgb(theme.border)))
                .child(cloud_sync_form_grid(behavior_rows));
        }
        let trailing = div()
            .flex()
            .items_center()
            .gap(px(8.0))
            .when(form_dirty, |row| {
                row.child(self.render_cloud_sync_status_chip(
                    self.i18n.t("plugin.cloud_sync.status.unsaved_changes"),
                    CloudSyncTone::Warning,
                ))
            })
            .child(self.render_cloud_sync_toolbar_button(
                "lucide/save.svg",
                "plugin.cloud_sync.actions.save_settings",
                if form_dirty {
                    CloudSyncActionTone::Accent
                } else {
                    CloudSyncActionTone::Muted
                },
                busy || !form_dirty,
                self.intent_listener(CloudSyncUiIntent::SaveConfiguration),
            ))
            .into_any_element();
        cloud_sync_titled_card(
            &self.tokens,
            self.render
                .section_title("plugin.cloud_sync.sections.connection_settings", cx),
            None,
            Some(trailing),
            card,
        )
    }

    pub(super) fn render_cloud_sync_scope_card(&self, cx: &mut App) -> AnyElement {
        let scope = normalize_sync_scope(
            Some(&self.cloud_sync.read(cx).controller.store.state().sync_scope),
            &[],
        );
        let toggles = vec![
            self.render_scope_bool_toggle(
                "plugin.cloud_sync.settings.sync_connections",
                scope.sync_connections,
                |scope, next| scope.sync_connections = Some(next),
                cx,
            ),
            self.render_scope_bool_toggle(
                "plugin.cloud_sync.settings.sync_forwards",
                scope.sync_forwards,
                |scope, next| scope.sync_forwards = Some(next),
                cx,
            ),
            self.render_scope_bool_toggle(
                "plugin.cloud_sync.settings.sync_quick_commands",
                scope.sync_quick_commands,
                |scope, next| scope.sync_quick_commands = Some(next),
                cx,
            ),
            self.render_scope_bool_toggle(
                "plugin.cloud_sync.settings.sync_serial_profiles",
                scope.sync_serial_profiles,
                |scope, next| scope.sync_serial_profiles = Some(next),
                cx,
            ),
            self.render_scope_bool_toggle(
                "plugin.cloud_sync.settings.sync_container_profiles",
                scope.sync_container_profiles,
                |scope, next| scope.sync_container_profiles = Some(next),
                cx,
            ),
            self.render_scope_bool_toggle(
                "plugin.cloud_sync.settings.sync_ble_profiles",
                scope.sync_ble_profiles,
                |scope, next| scope.sync_ble_profiles = Some(next),
                cx,
            ),
            self.render_scope_bool_toggle(
                "plugin.cloud_sync.settings.sync_telnet_profiles",
                scope.sync_telnet_profiles,
                |scope, next| scope.sync_telnet_profiles = Some(next),
                cx,
            ),
            self.render_scope_bool_toggle(
                "plugin.cloud_sync.settings.sync_mosh_profiles",
                scope.sync_mosh_profiles,
                |scope, next| scope.sync_mosh_profiles = Some(next),
                cx,
            ),
            self.render_scope_bool_toggle(
                "plugin.cloud_sync.settings.sync_et_profiles",
                scope.sync_et_profiles,
                |scope, next| scope.sync_et_profiles = Some(next),
                cx,
            ),
            self.render_scope_bool_toggle(
                "plugin.cloud_sync.settings.sync_remote_desktop_profiles",
                scope.sync_remote_desktop_profiles,
                |scope, next| scope.sync_remote_desktop_profiles = Some(next),
                cx,
            ),
            self.render_scope_bool_toggle(
                "plugin.cloud_sync.settings.sync_sensitive_credentials",
                scope.sync_sensitive_credentials,
                |scope, next| scope.sync_sensitive_credentials = Some(next),
                cx,
            ),
            self.render_scope_bool_toggle(
                "plugin.cloud_sync.settings.sync_app_settings",
                scope.sync_app_settings,
                |scope, next| scope.sync_app_settings = Some(next),
                cx,
            ),
            self.render_scope_bool_toggle(
                "plugin.cloud_sync.settings.sync_plugin_settings",
                scope.sync_plugin_settings,
                |scope, next| scope.sync_plugin_settings = Some(next),
                cx,
            ),
        ];

        let app_settings_subgroup = scope.sync_app_settings.then(|| {
            let mut section_toggles = Vec::with_capacity(OXIDE_APP_SETTINGS_SECTION_IDS.len() + 1);
            let mut enabled_count = 0usize;
            for section_id in OXIDE_APP_SETTINGS_SECTION_IDS {
                let section_id = (*section_id).to_string();
                let checked = scope.app_settings_sections.contains(&section_id);
                if checked {
                    enabled_count += 1;
                }
                let label = cloud_sync_app_settings_section_label_key(&section_id)
                    .map(|key| self.i18n.t(key))
                    .unwrap_or_else(|| section_id.clone());
                section_toggles.push(self.render_scope_section_toggle(
                    format!("cloud-sync-scope-section-{section_id}"),
                    label,
                    checked,
                    section_id,
                    cx,
                ));
            }
            section_toggles.push(self.render_scope_bool_toggle(
                "plugin.cloud_sync.settings.include_local_terminal_env_vars",
                scope.include_local_terminal_env_vars,
                |scope, next| scope.include_local_terminal_env_vars = Some(next),
                cx,
            ));
            let theme = self.tokens.ui;
            div()
                .w_full()
                .rounded(px(self.tokens.radii.md))
                .border_1()
                .border_color(rgb(theme.border))
                .bg(rgb(theme.bg_sunken))
                .p(px(12.0))
                .flex()
                .flex_col()
                .gap(px(10.0))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(rgb(theme.text_muted))
                                .child(self.i18n.t("plugin.cloud_sync.settings.sync_app_settings")),
                        )
                        .child(
                            div()
                                .text_size(px(self.tokens.metrics.ui_text_xs))
                                .text_color(rgb(theme.text_muted))
                                .child(format!(
                                    "{enabled_count} / {}",
                                    OXIDE_APP_SETTINGS_SECTION_IDS.len()
                                )),
                        ),
                )
                .child(cloud_sync_toggle_grid(&self.tokens, section_toggles))
        });

        cloud_sync_titled_card(
            &self.tokens,
            self.render
                .section_title("plugin.cloud_sync.sections.sync_scope", cx),
            None,
            None,
            self.render
                .plugin_card()
                .child(cloud_sync_toggle_grid(&self.tokens, toggles))
                .children(app_settings_subgroup),
        )
    }

    fn render_scope_bool_toggle(
        &self,
        label_key: &'static str,
        checked: bool,
        update: fn(&mut RawSyncScope, bool),
        cx: &mut App,
    ) -> AnyElement {
        let cloud_sync = self.cloud_sync.clone();
        self.render_toggle(
            label_key,
            checked,
            move |_event, _window, cx| {
                cloud_sync.update(cx, |cloud_sync, cx| {
                    if label_key == "plugin.cloud_sync.settings.sync_sensitive_credentials"
                        && !checked
                    {
                        cloud_sync.view.confirm = Some(CloudSyncConfirm::EnableSensitiveSync);
                        cloud_sync.view.confirm_presence.reopen();
                        // Pointer-opened confirms have no keyboard footer focus yet.
                        cloud_sync.view.confirm_focused_action = None;
                        cx.notify();
                        return;
                    }
                    update(
                        &mut cloud_sync.controller.store.state_mut().sync_scope,
                        !checked,
                    );
                    cloud_sync.clear_select_focus();
                    cx.emit(CloudSyncWorkspaceEvent::UiIntent(
                        CloudSyncUiIntent::FinishScopeEdit,
                    ));
                    cx.notify();
                });
                cx.stop_propagation();
            },
            cx,
        )
    }

    fn render_scope_section_toggle(
        &self,
        label_identity: String,
        label: String,
        checked: bool,
        section_id: String,
        cx: &mut App,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let cloud_sync = self.cloud_sync.clone();
        cloud_sync_toggle(
            &self.tokens,
            self.render.selectable_text(
                SelectableTextRole::NonSelectable,
                "cloud-sync-scope-section-toggle",
                label_identity,
                label,
                theme.text_muted,
                cx,
            ),
            checked,
            move |_event, _window, cx| {
                cloud_sync.update(cx, |cloud_sync, cx| {
                    let mut sections = normalize_sync_scope(
                        Some(&cloud_sync.controller.store.state().sync_scope),
                        &[],
                    )
                    .app_settings_sections;
                    if sections.iter().any(|section| section == &section_id) {
                        sections.retain(|section| section != &section_id);
                    } else {
                        sections.push(section_id.clone());
                    }
                    cloud_sync
                        .controller
                        .store
                        .state_mut()
                        .sync_scope
                        .app_settings_sections = Some(sections);
                    cloud_sync.clear_select_focus();
                    cx.emit(CloudSyncWorkspaceEvent::UiIntent(
                        CloudSyncUiIntent::FinishScopeEdit,
                    ));
                    cx.notify();
                });
                cx.stop_propagation();
            },
        )
    }

    fn render_text_field(
        &self,
        label_key: &str,
        input: SettingsInput,
        placeholder_key: &str,
        secret: bool,
        cx: &mut App,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let focused = self.input.focused_input == Some(input);
        let (anchor_id, viewport) = (self.input_anchors)(input);
        let input_control = {
            let cloud_sync = self.cloud_sync.read(cx);
            let value = if focused {
                self.input.active_value.as_deref().unwrap_or_default()
            } else {
                // Unfocused values remain borrowed from the Entity; secret text is
                // masked by the input primitive and never copied into the renderer.
                cloud_sync_form_input_value_ref(&cloud_sync.view.form, input).unwrap_or_default()
            };
            oxideterm_gpui_ui::text_input::text_input_with_viewport(
                &self.tokens,
                TextInputView {
                    value,
                    placeholder: self.i18n.t(placeholder_key),
                    focused,
                    caret_visible: self.input.caret_visible,
                    secret,
                    selected_all: false,
                    selected_range: self.input.selected_range.clone(),
                    marked_text: self.input.marked_text.as_deref(),
                },
                &viewport,
                self.input.active_offset,
            )
            .w_full()
            .min_w(px(0.0))
            .cursor(CursorStyle::IBeam)
        };
        let click_cloud_sync = self.cloud_sync.clone();
        let move_cloud_sync = self.cloud_sync.clone();
        let anchor_cloud_sync = self.cloud_sync.clone();
        cloud_sync_field_row(
            &self.tokens,
            div()
                .text_size(px(self.tokens.metrics.ui_text_xs))
                .font_weight(gpui::FontWeight::MEDIUM)
                .text_color(rgb(theme.text_muted))
                .child(self.render.selectable_text(
                    SelectableTextRole::NonSelectable,
                    "cloud-sync-text-field-label",
                    label_key,
                    self.i18n.t(label_key),
                    theme.text_muted,
                    cx,
                ))
                .into_any_element(),
            text_input_anchor_probe(
                anchor_id,
                input_control
                    .on_mouse_down(
                        MouseButton::Left,
                        move |event: &MouseDownEvent, window, cx| {
                            click_cloud_sync.update(cx, |cloud_sync, cx| {
                                cloud_sync.clear_select_focus();
                                cx.emit(CloudSyncWorkspaceEvent::UiIntent(
                                    CloudSyncUiIntent::BeginInputSelection {
                                        input,
                                        event: event.clone(),
                                        source_window: window.window_handle(),
                                    },
                                ));
                                cx.notify();
                            });
                            cx.stop_propagation();
                        },
                    )
                    .on_mouse_move(move |event: &MouseMoveEvent, window, cx| {
                        move_cloud_sync.update(cx, |_cloud_sync, cx| {
                            cx.emit(CloudSyncWorkspaceEvent::UiIntent(
                                CloudSyncUiIntent::UpdateInputSelection {
                                    event: event.clone(),
                                    source_window: window.window_handle(),
                                },
                            ));
                        });
                    }),
                move |anchor, window, cx| {
                    anchor_cloud_sync.update(cx, |_cloud_sync, cx| {
                        cx.emit(CloudSyncWorkspaceEvent::UiIntent(
                            CloudSyncUiIntent::UpdateInputAnchor {
                                anchor,
                                source_window: window.window_handle(),
                            },
                        ));
                    });
                },
            )
            .into_any_element(),
        )
    }

    fn render_secret_field(
        &self,
        label_key: &str,
        input: SettingsInput,
        placeholder_key: &str,
        secret_key: &'static str,
        cx: &mut App,
    ) -> AnyElement {
        let stored = {
            let state = self.cloud_sync.read(cx).controller.store.state();
            let key = if secret_key == secret_keys::SYNC_PASSWORD {
                state.settings.password_secret_key()
            } else {
                secret_key
            };
            state.secret_hints.get(key).copied().unwrap_or(false)
        };
        let placeholder = if stored {
            "plugin.cloud_sync.placeholders.secret_stored"
        } else {
            placeholder_key
        };
        let action = stored.then(|| {
            let label = self.i18n.t(label_key);
            let cloud_sync = self.cloud_sync.clone();
            self.render.inline_button(
                "plugin.cloud_sync.actions.clear_secret",
                move |_event, _window, cx| {
                    cloud_sync.update(cx, |cloud_sync, cx| {
                        cloud_sync.view.confirm = Some(CloudSyncConfirm::ClearSecret {
                            key: secret_key.to_string(),
                            label: label.clone(),
                        });
                        cloud_sync.view.confirm_presence.reopen();
                        // Pointer-opened confirms have no keyboard footer focus yet.
                        cloud_sync.view.confirm_focused_action = None;
                        cloud_sync.clear_select_focus();
                        cx.notify();
                    });
                    cx.stop_propagation();
                },
            )
        });
        cloud_sync_secret_row(
            self.render_text_field(label_key, input, placeholder, true, cx),
            action,
        )
    }

    pub(super) fn render_backend_select(&self, cx: &mut App) -> AnyElement {
        let label = {
            let cloud_sync = self.cloud_sync.read(cx);
            if cloud_sync.view.local_file_mode {
                self.i18n.t("plugin.cloud_sync.backend.local_file")
            } else {
                self.i18n.t(cloud_sync_backend_label_key(
                    &cloud_sync.view.form.backend_type,
                ))
            }
        };
        self.render_select_field(
            "plugin.cloud_sync.settings.sync_method",
            CloudSyncSelect::Backend,
            label,
            cx,
        )
    }

    fn render_auth_mode_select(&self, cx: &mut App) -> AnyElement {
        let current = match self.cloud_sync.read(cx).view.form.auth_mode {
            AuthMode::Bearer => self.i18n.t("plugin.cloud_sync.auth.bearer"),
            AuthMode::Basic => self.i18n.t("plugin.cloud_sync.auth.basic"),
            AuthMode::None => self.i18n.t("plugin.cloud_sync.auth.none"),
        };
        self.render_select_field(
            "plugin.cloud_sync.settings.auth_mode",
            CloudSyncSelect::AuthMode,
            current,
            cx,
        )
    }

    fn render_conflict_select(&self, cx: &mut App) -> AnyElement {
        let current = match self.cloud_sync.read(cx).view.form.default_conflict_strategy {
            ConflictStrategy::Merge => self.i18n.t("plugin.cloud_sync.conflict.merge"),
            ConflictStrategy::Replace => self.i18n.t("plugin.cloud_sync.conflict.replace"),
            ConflictStrategy::Skip => self.i18n.t("plugin.cloud_sync.conflict.skip"),
            ConflictStrategy::Rename => self.i18n.t("plugin.cloud_sync.conflict.rename"),
        };
        self.render_select_field(
            "plugin.cloud_sync.settings.default_conflict_strategy",
            CloudSyncSelect::ConflictStrategy,
            current,
            cx,
        )
    }

    fn selected_option_index(&self, select: CloudSyncSelect, cx: &App) -> usize {
        let cloud_sync = self.cloud_sync.read(cx);
        let settings = CloudSyncSettings {
            backend_type: cloud_sync.view.form.backend_type.clone(),
            auth_mode: cloud_sync.view.form.auth_mode.clone(),
            default_conflict_strategy: cloud_sync.view.form.default_conflict_strategy.clone(),
            ..CloudSyncSettings::default()
        };
        if select == CloudSyncSelect::Backend && self.cloud_sync.read(cx).view.local_file_mode {
            cloud_sync_select_options(&settings, select).len()
        } else {
            cloud_sync_selected_option_index(&settings, select)
        }
    }

    fn render_select_field(
        &self,
        label_key: &str,
        select: CloudSyncSelect,
        value: String,
        cx: &mut App,
    ) -> AnyElement {
        let (open, focused, focus_origin) = {
            let cloud_sync = self.cloud_sync.read(cx);
            (
                cloud_sync.view.open_select == Some(select),
                cloud_sync.view.focused_select == Some(select),
                cloud_sync.view.select_focus_origin,
            )
        };
        let focus_visible = browser_focus_visible(focused, focus_origin);
        let anchor_id = cloud_sync_select_anchor_id(select);
        let trigger = self.render_select_trigger(select, value, open, focused, focus_visible, cx);
        let anchor_cloud_sync = self.cloud_sync.clone();
        cloud_sync_select_field(
            &self.tokens,
            self.render.selectable_text(
                SelectableTextRole::NonSelectable,
                "cloud-sync-select-label",
                label_key,
                self.i18n.t(label_key),
                self.tokens.ui.text_muted,
                cx,
            ),
            div()
                .relative()
                .w_full()
                .child(select_anchor_probe(
                    anchor_id,
                    trigger,
                    move |anchor, window, cx| {
                        anchor_cloud_sync.update(cx, |_cloud_sync, cx| {
                            cx.emit(CloudSyncWorkspaceEvent::UiIntent(
                                CloudSyncUiIntent::UpdateSelectAnchor {
                                    anchor,
                                    source_window: window.window_handle(),
                                },
                            ));
                        });
                    },
                ))
                .into_any_element(),
            None,
        )
    }

    fn render_select_trigger(
        &self,
        select: CloudSyncSelect,
        value: String,
        open: bool,
        focused: bool,
        focus_visible: bool,
        cx: &mut App,
    ) -> AnyElement {
        let theme = self.tokens.ui;
        let selected_index = self.selected_option_index(select, cx);
        let cloud_sync = self.cloud_sync.clone();
        cloud_sync_select_trigger(
            &self.tokens,
            open,
            focused,
            focus_visible,
            self.render.selectable_text(
                SelectableTextRole::NonSelectable,
                "cloud-sync-select-value",
                format!("{select:?}"),
                value,
                theme.text,
                cx,
            ),
            move |_event, _window, cx| {
                cloud_sync.update(cx, |cloud_sync, cx| {
                    cloud_sync.toggle_pointer_select(select, selected_index);
                    cx.notify();
                });
                cx.stop_propagation();
            },
        )
    }

    fn render_toggle(
        &self,
        label_key: &str,
        checked: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        cx: &mut App,
    ) -> AnyElement {
        cloud_sync_toggle(
            &self.tokens,
            self.render.selectable_text(
                SelectableTextRole::NonSelectable,
                "cloud-sync-toggle-label",
                label_key,
                self.i18n.t(label_key),
                self.tokens.ui.text_muted,
                cx,
            ),
            checked,
            listener,
        )
    }

    fn render_form_toggle(
        &self,
        label_key: &str,
        checked: bool,
        listener: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
        cx: &mut App,
    ) -> AnyElement {
        cloud_sync_form_toggle(
            &self.tokens,
            self.render.selectable_text(
                SelectableTextRole::NonSelectable,
                "cloud-sync-form-toggle-label",
                label_key,
                self.i18n.t(label_key),
                self.tokens.ui.text_muted,
                cx,
            ),
            checked,
            listener,
        )
    }
}

impl CloudSyncPageRenderer {
    pub(super) fn render_cloud_sync_select_overlay(
        &self,
        anchor: Option<OverlayAnchor>,
        dismiss: impl Fn(&mut Window, &mut App) + 'static,
        cx: &mut App,
    ) -> Option<AnyElement> {
        // Cloud Sync uses one open state so dropdown rendering cannot outlive
        // logical dismissal or depend on the animation profile.
        let select = self.cloud_sync.read(cx).view.open_select?;
        let anchor = anchor?;
        let width =
            f32::from(anchor.bounds.size.width).max(self.tokens.metrics.ui_select_min_width);
        let mut popup = select_panel_overlay_popup_with_max_height(
            &self.tokens,
            width,
            self.tokens.metrics.ui_select_max_height,
        );
        let highlighted = self
            .cloud_sync
            .read(cx)
            .view
            .select_highlighted
            .filter(|(highlighted_select, _)| *highlighted_select == select)
            .map(|(_, index)| index)
            .unwrap_or_else(|| self.selected_option_index(select, cx));
        let options = self.cloud_sync.read(cx).select_options(&self.i18n, select);
        let owner = self.cloud_sync.clone();
        for (index, option) in options.into_iter().enumerate() {
            let label = option.label;
            let selected = option.selected;
            let action = option.action;
            let option_el = select_option_highlighted(
                &self.tokens,
                label.clone(),
                selected,
                highlighted == index,
            )
            .on_mouse_move({
                let owner = owner.clone();
                move |_, _, cx| {
                    owner.update(cx, |sync, cx| {
                        if sync.view.select_highlighted != Some((select, index)) {
                            sync.view.select_highlighted = Some((select, index));
                            cx.notify();
                        }
                    })
                }
            });
            popup = popup.child(select_option_action(option_el, false, false, {
                let owner = owner.clone();
                move |_, _, cx| {
                    owner.update(cx, |sync, cx| {
                        sync.close_select();
                        sync.view.select_focus_origin = Some(BrowserFocusOrigin::Pointer);
                        sync.apply_select_action(action.clone(), cx);
                    });
                    cx.stop_propagation();
                }
            }));
        }
        let popup = oxideterm_gpui_ui::motion::popover_zoom_enter(
            &self.tokens,
            "cloud-sync-select-popup",
            div().child(overlay_content_boundary(popup)),
            -4.0,
            point(0.5, 0.0),
        );

        let dismiss = std::rc::Rc::new(dismiss);
        let dismiss_left = dismiss.clone();
        Some(
            popover_backdrop()
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    dismiss_left(window, cx);
                    cx.stop_propagation();
                })
                .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                    dismiss(window, cx);
                    cx.stop_propagation();
                })
                .child(
                    deferred(
                        anchored()
                            .anchor(Corner::TopLeft)
                            .position(anchor.bounds.bottom_left())
                            .offset(point(
                                px(0.0),
                                px(self.tokens.metrics.settings_select_popup_gap),
                            ))
                            .position_mode(AnchoredPositionMode::Window)
                            .child(popup),
                    )
                    .with_priority(oxideterm_gpui_ui::modal::TAURI_POPOVER_LAYER_PRIORITY),
                )
                .into_any_element(),
        )
    }
}
pub fn cloud_sync_select_anchor_id(select: CloudSyncSelect) -> SelectAnchorId {
    match select {
        CloudSyncSelect::Backend => SelectAnchorId::CloudSyncBackend,
        CloudSyncSelect::AuthMode => SelectAnchorId::CloudSyncAuthMode,
        CloudSyncSelect::ConflictStrategy => SelectAnchorId::CloudSyncConflictStrategy,
    }
}
