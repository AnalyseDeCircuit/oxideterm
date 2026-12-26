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
        self.page().configuration(
            storage_rows,
            encryption_rows,
            behavior_rows,
            oauth_button.map(IntoElement::into_any_element),
            Some(trailing),
            cx,
        )
    }

    pub(super) fn render_cloud_sync_scope_card(&self, cx: &mut App) -> AnyElement {
        let scope = normalize_sync_scope(
            Some(&self.cloud_sync.read(cx).controller.store.state().sync_scope),
            &[],
        );
        use oxideterm_gpui_settings_view::cloud_sync::{SCOPE_FIELDS, ScopeField};
        let toggles = SCOPE_FIELDS
            .iter()
            .map(|&(field, label)| {
                let (checked, update): (bool, fn(&mut RawSyncScope, bool)) = match field {
                    ScopeField::Connections => {
                        (scope.sync_connections, |s, b| s.sync_connections = Some(b))
                    }
                    ScopeField::Forwards => (scope.sync_forwards, |s, b| s.sync_forwards = Some(b)),
                    ScopeField::QuickCommands => (scope.sync_quick_commands, |s, b| {
                        s.sync_quick_commands = Some(b)
                    }),
                    ScopeField::SerialProfiles => (scope.sync_serial_profiles, |s, b| {
                        s.sync_serial_profiles = Some(b)
                    }),
                    ScopeField::ContainerProfiles => (scope.sync_container_profiles, |s, b| {
                        s.sync_container_profiles = Some(b)
                    }),
                    ScopeField::BleProfiles => (scope.sync_ble_profiles, |s, b| {
                        s.sync_ble_profiles = Some(b)
                    }),
                    ScopeField::TelnetProfiles => (scope.sync_telnet_profiles, |s, b| {
                        s.sync_telnet_profiles = Some(b)
                    }),
                    ScopeField::MoshProfiles => (scope.sync_mosh_profiles, |s, b| {
                        s.sync_mosh_profiles = Some(b)
                    }),
                    ScopeField::EtProfiles => {
                        (scope.sync_et_profiles, |s, b| s.sync_et_profiles = Some(b))
                    }
                    ScopeField::RemoteDesktopProfiles => {
                        (scope.sync_remote_desktop_profiles, |s, b| {
                            s.sync_remote_desktop_profiles = Some(b)
                        })
                    }
                    ScopeField::SensitiveCredentials => {
                        (scope.sync_sensitive_credentials, |s, b| {
                            s.sync_sensitive_credentials = Some(b)
                        })
                    }
                    ScopeField::AppSettings => (scope.sync_app_settings, |s, b| {
                        s.sync_app_settings = Some(b)
                    }),
                    ScopeField::PluginSettings => (scope.sync_plugin_settings, |s, b| {
                        s.sync_plugin_settings = Some(b)
                    }),
                };
                self.render_scope_bool_toggle(label, checked, update, cx)
            })
            .collect();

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
            let modern = self.tokens.is_modern_shell();
            div()
                .w_full()
                .rounded(px(if modern {
                    self.tokens.radii.lg.max(12.0)
                } else {
                    self.tokens.radii.md
                }))
                .border_1()
                .border_color(if modern {
                    oxideterm_gpui_ui::control_border_color(&self.tokens)
                } else {
                    rgb(theme.border)
                })
                .bg(if modern {
                    oxideterm_gpui_ui::control_field_fill_color(&self.tokens)
                } else {
                    rgb(theme.bg_sunken)
                })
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

        self.page().scope(toggles, app_settings_subgroup, cx)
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
        oxideterm_gpui_settings_view::cloud_sync::anchored_config_field(
            &self.tokens,
            self.render.selectable_text(
                SelectableTextRole::NonSelectable,
                "cloud-sync-select-label",
                label_key,
                self.i18n.t(label_key),
                self.tokens.ui.text_muted,
                cx,
            ),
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
        let select_owner = owner.clone();
        oxideterm_gpui_settings_view::select_menu::select_popup(
            &self.tokens,
            "cloud-sync-select-popup",
            anchor,
            highlighted,
            options
                .into_iter()
                .map(|option| (option.label, option.selected, option.action)),
            move |index, cx| {
                owner.update(cx, |sync, cx| {
                    if sync.view.select_highlighted != Some((select, index)) {
                        sync.view.select_highlighted = Some((select, index));
                        cx.notify();
                    }
                })
            },
            move |action, cx| {
                select_owner.update(cx, |sync, cx| {
                    sync.close_select();
                    sync.view.select_focus_origin = Some(BrowserFocusOrigin::Pointer);
                    sync.apply_select_action(action, cx);
                })
            },
            dismiss,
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
